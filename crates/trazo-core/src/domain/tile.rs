//! @file tile.rs
//! @brief Almacenamiento disperso por bloques RGBA8 con copia al escribir.

use std::collections::HashMap;
use std::sync::Arc;

use super::{Dimensiones, Error};

/// @brief Lado de bloque en píxeles; cada bloque completo ocupa 64 KiB de muestras.
pub const LADO_BLOQUE_PX: u32 = 128;
const MUESTRAS: usize = (LADO_BLOQUE_PX * LADO_BLOQUE_PX) as usize;
const VACIO: Pixel = [0; 4];

/// @brief Muestra RGBA8 en sRGB con alfa recto; alfa cero se normaliza a `[0; 4]`.
pub type Pixel = [u8; 4];
pub(super) type Clave = (u32, u32);

/// @brief Bloque denso de `128 × 128` píxeles con recuento de muestras no transparentes.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Bloque {
    pub(super) pixeles: Vec<Pixel>,
    ocupados: usize,
}
impl Bloque {
    /// @brief Recalcula el recuento de píxeles no vacíos del bloque.
    /// @return `true` si el bloque conserva al menos un píxel visible.
    pub(super) fn actualizar_ocupacion(&mut self) -> bool {
        self.ocupados = self.pixeles.iter().filter(|p| **p != VACIO).count();
        self.ocupados > 0
    }

    /// @brief Reserva un bloque completamente transparente de 64 KiB.
    /// @return Bloque inicializado o `Error::SinMemoria`.
    pub(super) fn crear() -> Result<Self, Error> {
        let mut pixeles = Vec::new();
        pixeles
            .try_reserve_exact(MUESTRAS)
            .map_err(|_| Error::SinMemoria)?;
        pixeles.resize(MUESTRAS, VACIO);
        Ok(Self {
            pixeles,
            ocupados: 0,
        })
    }
}

/// @brief Bloque validado compartido entre capas y fotogramas.
pub struct BloqueRaster(Arc<Bloque>);

impl BloqueRaster {
    /// @brief Rechaza longitudes incorrectas, bloques vacíos y alfa cero con color.
    pub fn crear(pixeles: Vec<Pixel>) -> Result<Self, Error> {
        if pixeles.len() != MUESTRAS || pixeles.iter().any(|p| p[3] == 0 && *p != VACIO) {
            return Err(Error::DatosInvalidos);
        }
        let mut bloque = Bloque {
            pixeles,
            ocupados: 0,
        };
        if !bloque.actualizar_ocupacion() {
            return Err(Error::DatosInvalidos);
        }
        Ok(Self(Arc::new(bloque)))
    }
}

/// @brief Superficie dispersa RGBA8; clonar duplica el índice y comparte bloques por `Arc`.
#[derive(Clone, Eq)]
pub struct Capa {
    dimensiones: Dimensiones,
    pub(super) bloques: HashMap<Clave, Arc<Bloque>>,
}
impl PartialEq for Capa {
    fn eq(&self, otro: &Self) -> bool {
        self.dimensiones == otro.dimensiones
            && self.bloques.len() == otro.bloques.len()
            && self.bloques.iter().all(|(clave, a)| {
                otro.bloques
                    .get(clave)
                    .is_some_and(|b| Arc::ptr_eq(a, b) || a == b)
            })
    }
}
impl Capa {
    /// @brief Crea una capa vacía sin reservar bloques transparentes.
    /// @param dimensiones Límites inmutables del lienzo en píxeles.
    /// @return Capa transparente.
    #[must_use]
    pub fn crear(dimensiones: Dimensiones) -> Self {
        Self {
            dimensiones,
            bloques: HashMap::new(),
        }
    }

    /// @brief Devuelve las dimensiones inmutables de la capa.
    /// @return Dimensiones en píxeles.
    #[must_use]
    pub fn dimensiones(&self) -> Dimensiones {
        self.dimensiones
    }

    /// @brief Cuenta los bloques presentes en el índice, incluidos los compartidos.
    /// @return Número de bloques asignados.
    #[must_use]
    pub fn contar_bloques(&self) -> usize {
        self.bloques.len()
    }

    /// @brief Enlaza un bloque sin sobrescribir otro ni admitir píxeles fuera del lienzo.
    pub fn enlazar(&mut self, x: u32, y: u32, bloque: &BloqueRaster) -> Result<(), Error> {
        let lado = LADO_BLOQUE_PX;
        let w = self.dimensiones.ancho_px();
        let h = self.dimensiones.alto_px();
        if x >= w.div_ceil(lado) || y >= h.div_ceil(lado) || self.tiene_bloque(x, y) {
            return Err(Error::DatosInvalidos);
        }
        if ((x + 1) * lado > w || (y + 1) * lado > h)
            && (0u32..)
                .zip(&bloque.0.pixeles)
                .any(|(i, p)| *p != VACIO && (x * lado + i % lado >= w || y * lado + i / lado >= h))
        {
            return Err(Error::FueraDelLienzo);
        }
        self.bloques.try_reserve(1).map_err(|_| Error::SinMemoria)?;
        self.bloques.insert((x, y), bloque.0.clone());
        Ok(())
    }

    /// @brief Consulta el índice disperso con coordenadas de bloque.
    #[must_use]
    pub fn tiene_bloque(&self, x: u32, y: u32) -> bool {
        self.bloques.contains_key(&(x, y))
    }

    /// @brief Itera sobre los bloques presentes con sus muestras RGBA8 completas.
    /// @return Iterador de `((bx, by), &[Pixel])`, incluido el margen transparente.
    pub fn bloques(&self) -> impl Iterator<Item = ((u32, u32), &[Pixel])> {
        self.bloques
            .iter()
            .map(|(&clave, bloque)| (clave, bloque.pixeles.as_slice()))
    }

    /// @brief Traduce una coordenada de píxel a clave de bloque e índice local.
    /// @param x Columna en píxeles.
    /// @param y Fila en píxeles.
    /// @return `Ok((clave, indice))` o `Error::FueraDelLienzo`.
    pub(super) fn localizar(&self, x: u32, y: u32) -> Result<(Clave, usize), Error> {
        let lado = LADO_BLOQUE_PX;
        if x >= self.dimensiones.ancho_px || y >= self.dimensiones.alto_px {
            return Err(Error::FueraDelLienzo);
        }
        let indice =
            usize::try_from((y % lado) * lado + x % lado).map_err(|_| Error::DimensionInvalida)?;
        Ok(((x / lado, y / lado), indice))
    }

    /// @brief Lee un píxel sin materializar bloques transparentes.
    /// @param x Columna en píxeles.
    /// @param y Fila en píxeles.
    /// @return Color RGBA8 o `Error::FueraDelLienzo`.
    pub fn leer_pixel(&self, x: u32, y: u32) -> Result<Pixel, Error> {
        let (clave, indice) = self.localizar(x, y)?;
        Ok(self
            .bloques
            .get(&clave)
            .map_or(VACIO, |b| b.pixeles[indice]))
    }

    /// @brief Escribe un píxel separando solo el bloque afectado mediante copia al escribir.
    /// @param x Columna en píxeles.
    /// @param y Fila en píxeles.
    /// @param color Muestra RGBA8; alfa cero se normaliza y puede liberar el bloque.
    /// @return `Ok(true)` si cambió el contenido, `Ok(false)` si era idéntico, o `Error`.
    pub fn escribir_pixel(&mut self, x: u32, y: u32, color: Pixel) -> Result<bool, Error> {
        let (clave, indice) = self.localizar(x, y)?;
        let nuevo = if color[3] == 0 { VACIO } else { color };
        let anterior = self
            .bloques
            .get(&clave)
            .map_or(VACIO, |b| b.pixeles[indice]);
        if anterior == nuevo {
            return Ok(false);
        }
        if nuevo == VACIO && self.bloques.get(&clave).is_some_and(|b| b.ocupados == 1) {
            self.bloques.remove(&clave);
            return Ok(true);
        }
        if !self.bloques.contains_key(&clave) {
            self.bloques.try_reserve(1).map_err(|_| Error::SinMemoria)?;
        }
        let compartido = match self.bloques.entry(clave) {
            std::collections::hash_map::Entry::Vacant(entrada) => {
                entrada.insert(Arc::new(Bloque::crear()?))
            }
            std::collections::hash_map::Entry::Occupied(entrada) => entrada.into_mut(),
        };
        let bloque = Arc::make_mut(compartido);
        if anterior == VACIO {
            bloque.ocupados += 1;
        }
        if nuevo == VACIO {
            bloque.ocupados -= 1;
        }
        bloque.pixeles[indice] = nuevo;
        Ok(true)
    }
    /// @brief Visita por tramos contiguos los bloques presentes recortados al lienzo.
    /// @param visitar Recibe `(indice_lineal, segmento_pixeles)`.
    /// @return `Ok(())` o `Error::DimensionInvalida`.
    pub fn recorrer_segmentos(
        &self,
        mut visitar: impl FnMut(usize, &[Pixel]),
    ) -> Result<(), Error> {
        let ancho =
            usize::try_from(self.dimensiones.ancho_px).map_err(|_| Error::DimensionInvalida)?;
        let alto =
            usize::try_from(self.dimensiones.alto_px).map_err(|_| Error::DimensionInvalida)?;
        let lado = usize::try_from(LADO_BLOQUE_PX).map_err(|_| Error::DimensionInvalida)?;
        for (&(x, y), bloque) in &self.bloques {
            let columna = usize::try_from(x).map_err(|_| Error::DimensionInvalida)? * lado;
            let fila = usize::try_from(y).map_err(|_| Error::DimensionInvalida)? * lado;
            let cantidad = lado.min(ancho - columna);
            for (i, segmento) in bloque
                .pixeles
                .chunks_exact(lado)
                .take(alto - fila)
                .enumerate()
            {
                visitar((fila + i) * ancho + columna, &segmento[..cantidad]);
            }
        }
        Ok(())
    }
    /// @brief Copia una fila completa por tramos contiguos rellenando huecos con transparencia.
    /// @param y Índice de fila en píxeles.
    /// @param destino Búfer de longitud exacta igual al ancho del lienzo.
    /// @return `Ok(())` o `Error::LongitudInvalida` / `Error::FueraDelLienzo`.
    pub fn copiar_fila(&self, y: u32, destino: &mut [Pixel]) -> Result<(), Error> {
        let ancho =
            usize::try_from(self.dimensiones.ancho_px).map_err(|_| Error::DimensionInvalida)?;
        let lado = usize::try_from(LADO_BLOQUE_PX).map_err(|_| Error::DimensionInvalida)?;
        if destino.len() != ancho {
            return Err(Error::LongitudInvalida);
        }
        if y >= self.dimensiones.alto_px {
            return Err(Error::FueraDelLienzo);
        }
        let inicio =
            usize::try_from(y % LADO_BLOQUE_PX).map_err(|_| Error::DimensionInvalida)? * lado;
        for (columna, segmento) in (0_u32..).zip(destino.chunks_mut(lado)) {
            let clave = (columna, y / LADO_BLOQUE_PX);
            if let Some(bloque) = self.bloques.get(&clave) {
                segmento.copy_from_slice(&bloque.pixeles[inicio..inicio + segmento.len()]);
            } else {
                segmento.fill(VACIO);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod pruebas {
    use std::sync::Arc;

    use super::{Capa, Dimensiones, Error, Pixel, VACIO};
    use crate::Documento;

    const ROJO: Pixel = [255, 0, 0, 255];
    const VERDE: Pixel = [0, 255, 0, 128];

    #[test]
    fn rechazar_dimensiones_invalidas() {
        for (ancho, alto) in [(0, 1), (1, 0), (16385, 8), (1, u32::MAX)] {
            assert_eq!(
                Dimensiones::crear(ancho, alto),
                Err(Error::DimensionInvalida)
            );
        }
    }

    #[test]
    fn lienzo_grande_vacio_no_reserva_bloques() -> Result<(), Error> {
        let mut capa = Capa::crear(Dimensiones::crear(16384, 16384)?);
        assert_eq!(capa.leer_pixel(16383, 16383)?, VACIO);
        assert!(!capa.escribir_pixel(0, 0, [255, 0, 128, 0])?);
        assert_eq!(capa.contar_bloques(), 0);
        capa.escribir_pixel(16383, 16383, ROJO)?;
        assert_eq!(capa.contar_bloques(), 1);
        Ok(())
    }

    #[test]
    fn rechazar_coordenadas_sin_cambiar_la_capa() -> Result<(), Error> {
        let mut capa = Capa::crear(Dimensiones::crear(8, 4)?);
        for (x, y) in [(8, 0), (7, 4), (u32::MAX, 0)] {
            assert_eq!(capa.escribir_pixel(x, y, ROJO), Err(Error::FueraDelLienzo));
            assert_eq!(capa.leer_pixel(x, y), Err(Error::FueraDelLienzo));
        }
        assert_eq!(capa.contar_bloques(), 0);
        Ok(())
    }

    #[test]
    fn cuatro_esquinas_de_bloques_adyacentes() -> Result<(), Error> {
        let mut capa = Capa::crear(Dimensiones::crear(129, 129)?);
        let puntos = [
            (127, 127, ROJO),
            (128, 127, VERDE),
            (127, 128, VERDE),
            (128, 128, ROJO),
        ];
        for (x, y, color) in puntos {
            capa.escribir_pixel(x, y, color)?;
        }
        assert_eq!(capa.contar_bloques(), 4);
        for (x, y, color) in puntos {
            assert_eq!(capa.leer_pixel(x, y)?, color);
        }
        Ok(())
    }

    #[test]
    fn borrar_ultimo_pixel_libera_bloque_solo_en_copia() -> Result<(), Error> {
        let mut original = Capa::crear(Dimensiones::crear(8, 8)?);
        original.escribir_pixel(0, 0, ROJO)?;
        original.escribir_pixel(1, 0, VERDE)?;
        original.escribir_pixel(1, 0, ROJO)?;
        original.escribir_pixel(0, 0, VACIO)?;
        assert_eq!(original.contar_bloques(), 1);
        let mut copia = original.clone();
        copia.escribir_pixel(1, 0, VACIO)?;
        assert_eq!(copia.contar_bloques(), 0);
        assert_eq!(original.leer_pixel(1, 0)?, ROJO);
        Ok(())
    }

    #[test]
    fn duplicar_comparte_y_escribir_separa_solo_el_bloque_modificado() -> Result<(), Error> {
        let mut documento = Documento::crear(Dimensiones::crear(256, 128)?);
        let inicial = documento.primero();
        let base = documento.editar_capa(inicial)?;
        base.escribir_pixel(1, 1, ROJO)?;
        base.escribir_pixel(129, 1, VERDE)?;
        let copia = documento.duplicar_fotograma(inicial)?;
        let compartido = |d: &Documento, clave| -> Result<bool, Error> {
            let a = &d.obtener_capa(inicial)?.bloques;
            let b = &d.obtener_capa(copia)?.bloques;
            Ok(Arc::ptr_eq(&a[&clave], &b[&clave]))
        };
        assert!(compartido(&documento, (0, 0))? && compartido(&documento, (1, 0))?);
        assert!(!documento.editar_capa(copia)?.escribir_pixel(1, 1, ROJO)?);
        assert!(compartido(&documento, (0, 0))?);
        documento.editar_capa(copia)?.escribir_pixel(1, 1, VERDE)?;
        assert!(!compartido(&documento, (0, 0))?);
        assert!(compartido(&documento, (1, 0))?);
        assert_eq!(documento.obtener_capa(inicial)?.leer_pixel(1, 1)?, ROJO);
        assert_eq!(documento.obtener_capa(copia)?.leer_pixel(1, 1)?, VERDE);
        documento
            .editar_capa(inicial)?
            .escribir_pixel(129, 1, ROJO)?;
        assert_eq!(documento.obtener_capa(copia)?.leer_pixel(129, 1)?, VERDE);
        Ok(())
    }

    #[test]
    fn mil_duplicados_comparten_un_bloque() -> Result<(), Error> {
        let mut documento = Documento::crear(Dimensiones::crear(1920, 1080)?);
        let inicial = documento.primero();
        documento.editar_capa(inicial)?.escribir_pixel(0, 0, ROJO)?;
        for _ in 0..1000 {
            documento.duplicar_fotograma(inicial)?;
        }
        let bloque = &documento.obtener_capa(inicial)?.bloques[&(0, 0)];
        assert_eq!(Arc::strong_count(bloque), 1001);
        Ok(())
    }

    #[test]
    fn fila_parcial_limpia_segmentos_vacios() -> Result<(), Error> {
        let mut capa = Capa::crear(Dimensiones::crear(130, 1)?);
        let mut fila = [ROJO; 130];
        capa.escribir_pixel(129, 0, VERDE)?;
        capa.copiar_fila(0, &mut fila)?;
        assert_eq!(fila[..129], [VACIO; 129]);
        assert_eq!(fila[129], VERDE);
        assert_eq!(capa.copiar_fila(1, &mut fila), Err(Error::FueraDelLienzo));
        assert_eq!(
            capa.copiar_fila(0, &mut fila[..129]),
            Err(Error::LongitudInvalida)
        );
        Ok(())
    }
}
