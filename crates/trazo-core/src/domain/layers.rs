//! @file layers.rs
//! @brief Colección y acciones de capas de un fotograma.

use super::{BYTES_BLOQUE, Capa, Deformacion, Dimensiones, Error};

/// @brief Número máximo de capas admitido por fotograma y formato multicapa.
pub const MAX_CAPAS: usize = 16;

/// @brief Identificador estable de capa dentro del fotograma, independiente del orden.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct IdCapa(pub u32);

/// @brief Identificador de carpeta de agrupación plana (sin ciclos por construcción).
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub struct IdCarpeta(pub u32);

/// @brief Modo de mezcla separable por canal en sRGB recto.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Default)]
pub enum ModoMezcla {
    /// @brief Composición fuente sobre fondo (`source-over`).
    #[default]
    Normal,
    /// @brief Oscurece multiplicando los canales (`multiply`).
    Multiplicar,
    /// @brief Aclara invirtiendo el producto (`screen`).
    Trama,
    /// @brief Combina multiplicar y trama según el fondo (`overlay`).
    Superponer,
    /// @brief Conserva el mínimo por canal (`darken`).
    Oscurecer,
    /// @brief Conserva el máximo por canal (`lighten`).
    Aclarar,
    /// @brief Diferencia absoluta por canal (`difference`).
    Diferencia,
    /// @brief Contraste suave equivalente a diferencia reducida (`exclusion`).
    Exclusion,
    /// @brief Sobreexponer color (`color-dodge`).
    Sobreexponer,
    /// @brief Subexponer color (`color-burn`).
    Subexponer,
    /// @brief Luz fuerte (`hard-light`).
    LuzFuerte,
    /// @brief Luz suave (`soft-light`).
    LuzSuave,
}

impl ModoMezcla {
    /// @brief Lista completa de modos admitidos en orden de interfaz.
    pub const TODOS: [Self; 12] = [
        Self::Normal,
        Self::Multiplicar,
        Self::Trama,
        Self::Superponer,
        Self::Oscurecer,
        Self::Aclarar,
        Self::Diferencia,
        Self::Exclusion,
        Self::Sobreexponer,
        Self::Subexponer,
        Self::LuzFuerte,
        Self::LuzSuave,
    ];

    /// @brief Devuelve el código binario estable del modo para persistencia.
    /// @return Código en `[0, 11]`.
    #[must_use]
    pub const fn codigo(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::Multiplicar => 1,
            Self::Trama => 2,
            Self::Superponer => 3,
            Self::Oscurecer => 4,
            Self::Aclarar => 5,
            Self::Diferencia => 6,
            Self::Exclusion => 7,
            Self::Sobreexponer => 8,
            Self::Subexponer => 9,
            Self::LuzFuerte => 10,
            Self::LuzSuave => 11,
        }
    }

    /// @brief Reconstruye un modo de mezcla desde su código binario.
    /// @param codigo Código almacenado en disco.
    /// @return `Some(ModoMezcla)` o `None` si es desconocido.
    #[must_use]
    pub const fn desde_codigo(codigo: u8) -> Option<Self> {
        match codigo {
            0 => Some(Self::Normal),
            1 => Some(Self::Multiplicar),
            2 => Some(Self::Trama),
            3 => Some(Self::Superponer),
            4 => Some(Self::Oscurecer),
            5 => Some(Self::Aclarar),
            6 => Some(Self::Diferencia),
            7 => Some(Self::Exclusion),
            8 => Some(Self::Sobreexponer),
            9 => Some(Self::Subexponer),
            10 => Some(Self::LuzFuerte),
            11 => Some(Self::LuzSuave),
            _ => None,
        }
    }

    /// @brief Devuelve el nombre visible del modo en español.
    /// @return Etiqueta estática para interfaz.
    #[must_use]
    pub const fn nombre(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Multiplicar => "Multiplicar",
            Self::Trama => "Trama",
            Self::Superponer => "Superponer",
            Self::Oscurecer => "Oscurecer",
            Self::Aclarar => "Aclarar",
            Self::Diferencia => "Diferencia",
            Self::Exclusion => "Exclusión",
            Self::Sobreexponer => "Sobreexponer color",
            Self::Subexponer => "Subexponer color",
            Self::LuzFuerte => "Luz fuerte",
            Self::LuzSuave => "Luz suave",
        }
    }
}

/// @brief Rango inclusivo de fotogramas durante el cual una capa permanece expuesta.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Exposicion {
    inicio: u32,
    fin: u32,
}

impl Exposicion {
    /// @brief Construye una exposición validada con `inicio <= fin`.
    /// @param inicio Índice inclusivo del primer fotograma.
    /// @param fin Índice inclusivo del último fotograma.
    /// @return `Ok(Exposicion)` o `Error::DatosInvalidos`.
    pub fn crear(inicio: u32, fin: u32) -> Result<Self, Error> {
        if inicio > fin {
            return Err(Error::DatosInvalidos);
        }
        Ok(Self { inicio, fin })
    }

    /// @brief Devuelve el fotograma inicial inclusivo.
    /// @return Índice inicial.
    #[must_use]
    pub const fn inicio(self) -> u32 {
        self.inicio
    }

    /// @brief Devuelve el fotograma final inclusivo.
    /// @return Índice final.
    #[must_use]
    pub const fn fin(self) -> u32 {
        self.fin
    }

    /// @brief Comprueba si la exposición cubre el fotograma indicado.
    /// @param fotograma Índice de fotograma a consultar.
    /// @return `true` si `inicio <= fotograma <= fin`.
    #[must_use]
    pub const fn contiene(self, fotograma: u32) -> bool {
        fotograma >= self.inicio && fotograma <= self.fin
    }
}

/// @brief Máximo de vértices de una trayectoria libre.
pub const MAX_VERTICES_CAMINO: usize = 256;

/// @brief Polilínea compartida con longitudes acumuladas Q16.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RutaLibre(std::sync::Arc<[([i16; 2], u64)]>);

impl RutaLibre {
    /// @brief Valida la polilínea relativa y calcula sus longitudes una sola vez.
    pub fn crear(puntos: &[[i16; 2]]) -> Result<Self, Error> {
        if !(2..=MAX_VERTICES_CAMINO).contains(&puntos.len()) || puntos[0] != [0, 0] {
            return Err(Error::DatosInvalidos);
        }
        let mut tabla = Vec::new();
        tabla
            .try_reserve_exact(puntos.len())
            .map_err(|_| Error::SinMemoria)?;
        tabla.push(([0, 0], 0));
        let mut longitud = 0;
        for (&a, &b) in puntos.iter().zip(&puntos[1..]) {
            if a == b {
                return Err(Error::DatosInvalidos);
            }
            let x = f64::from(i32::from(b[0]) - i32::from(a[0]));
            let y = f64::from(i32::from(b[1]) - i32::from(a[1]));
            longitud += (x.hypot(y) * 65536.).round() as u64;
            tabla.push((b, longitud));
        }
        Ok(Self(tabla.into()))
    }

    /// @brief Itera los vértices originales para presentar o guardar.
    pub fn puntos(&self) -> impl ExactSizeIterator<Item = [i16; 2]> + '_ {
        self.0.iter().map(|&(p, _)| p)
    }

    fn evaluar(&self, t: f64) -> [i32; 2] {
        let fin = self.0.len() - 1;
        if t == 1. {
            return self.0[fin].0.map(i32::from);
        }
        let distancia = self.0[fin].1 as f64 * t;
        let i = self
            .0
            .partition_point(|&(_, s)| (s as f64) <= distancia)
            .clamp(1, fin);
        let (a, inicio) = self.0[i - 1];
        let (b, fin) = self.0[i];
        let fraccion = (distancia - inicio as f64) / (fin - inicio) as f64;
        std::array::from_fn(|j| {
            (f64::from(a[j]) + f64::from(i32::from(b[j]) - i32::from(a[j])) * fraccion).round()
                as i32
        })
    }
}

/// @brief Geometría de movimiento relativa a la posición original.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Camino {
    Recta([i16; 2]),
    Circulo(i16),
    /// @brief Rectángulo cerrado dado por su esquina opuesta firmada.
    Cuadro([i16; 2]),
    /// @brief Camino a mano alzada por longitud de arco.
    Libre(RutaLibre),
}

/// @brief Trayectoria y ritmo guardados sin replicar el dibujo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Movimiento {
    inicio: u16,
    fin: u16,
    camino: Camino,
    ritmo: super::Interpolacion,
}

impl Movimiento {
    /// @brief Valida un intervalo inclusivo y una geometría no nula.
    pub fn crear(
        inicio: u16,
        fin: u16,
        camino: Camino,
        ritmo: super::Interpolacion,
    ) -> Result<Self, Error> {
        use super::Interpolacion::{Acelerar, Frenar, Lineal, Suave};
        if inicio >= fin
            || usize::from(fin) >= super::MAX_FOTOGRAMAS
            || !matches!(ritmo, Lineal | Suave | Acelerar | Frenar)
            || match camino {
                Camino::Recta(d) => d == [0, 0],
                Camino::Libre(_) => false,
                Camino::Cuadro([x, y]) => x == 0 || y == 0,
                Camino::Circulo(r) => r == 0 || r.unsigned_abs() > 4096,
            }
        {
            return Err(Error::DatosInvalidos);
        }
        Ok(Self {
            inicio,
            fin,
            camino,
            ritmo,
        })
    }

    /// @brief Devuelve el contrato persistente de la trayectoria.
    pub const fn datos(&self) -> (u16, u16, &Camino, super::Interpolacion) {
        (self.inicio, self.fin, &self.camino, self.ritmo)
    }

    /// @brief Coste máximo de conservar la geometría en el historial.
    pub(super) fn memoria_bytes(&self) -> usize {
        match &self.camino {
            Camino::Libre(ruta) => size_of_val(ruta.0.as_ref()) + 2 * size_of::<usize>(),
            _ => 0,
        }
    }

    /// @brief Evalúa la traslación una vez por instante. Fuera del intervalo no hay exposición.
    pub fn desplazamiento(&self, tiempo: u32) -> Option<[i32; 2]> {
        let inicio = u32::from(self.inicio);
        let fin = u32::from(self.fin);
        if !(inicio..=fin).contains(&tiempo) {
            return None;
        }
        let t = self
            .ritmo
            .evaluar(f64::from(tiempo - inicio) / f64::from(fin - inicio))
            .ok()?;
        Some(match &self.camino {
            Camino::Libre(ruta) => ruta.evaluar(t),
            Camino::Recta(delta) => delta.map(|d| (f64::from(d) * t).round() as i32),
            Camino::Cuadro([x, y]) => {
                let [w, h] = [*x, *y].map(|d| f64::from(d.unsigned_abs()));
                let recorrido = 2. * (w + h) * t;
                let [dx, dy] = if recorrido <= w {
                    [recorrido, 0.]
                } else if recorrido <= w + h {
                    [w, recorrido - w]
                } else if recorrido <= 2. * w + h {
                    [2. * w + h - recorrido, h]
                } else {
                    [0., 2. * (w + h) - recorrido]
                };
                [
                    dx.round() as i32 * i32::from(x.signum()),
                    dy.round() as i32 * i32::from(y.signum()),
                ]
            }
            Camino::Circulo(_) if tiempo == inicio || tiempo == fin => [0, 0],
            Camino::Circulo(r) => {
                let (s, c) = (std::f64::consts::TAU * t).sin_cos();
                [
                    (f64::from(r.unsigned_abs()) * (1. - c)).round() as i32,
                    (f64::from(*r) * s).round() as i32,
                ]
            }
        })
    }
}

/// @brief Capa rasterizada junto con sus propiedades de composición.
#[derive(Clone, PartialEq, Eq)]
pub struct EntradaCapa {
    /// @brief Identificador estable de la capa.
    pub id: IdCapa,
    /// @brief Contenido RGBA8 sin multiplicar por `opacidad`.
    pub pixeles: Capa,
    /// @brief Indica si participa en la composición; oculta conserva sus bloques.
    pub visible: bool,
    /// @brief Protege píxeles y pose de las operaciones de edición.
    pub bloqueada: bool,
    /// @brief Factor de opacidad en `[0, 255]`.
    pub opacidad: u8,
    /// @brief Modo de mezcla aplicado al componer sobre el fondo.
    pub modo: ModoMezcla,
    /// @brief Si es `true`, recorta el alfa al alfa de la capa base visible inferior.
    pub recortar: bool,
    /// @brief Carpeta opcional que agrupa capas sin jerarquía cíclica.
    pub carpeta: Option<IdCarpeta>,
    /// @brief Rango opcional de fotogramas en los que la capa está expuesta.
    pub exposicion: Option<Exposicion>,
    /// @brief Pose editable sobre los píxeles originales.
    pub deformacion: Option<Deformacion>,
    /// @brief Traslación temporal sobre los píxeles o su pose.
    pub movimiento: Option<Movimiento>,
}

impl EntradaCapa {
    /// @brief Crea una capa visible, opaca y sin propiedades avanzadas.
    /// @param id Identificador estable de la capa.
    /// @param pixeles Superficie rasterizada de la capa.
    /// @return Entrada inicializada con valores predeterminados.
    #[must_use]
    pub fn nueva(id: IdCapa, pixeles: Capa) -> Self {
        Self {
            id,
            pixeles,
            visible: true,
            bloqueada: false,
            opacidad: 255,
            modo: ModoMezcla::Normal,
            recortar: false,
            carpeta: None,
            exposicion: None,
            deformacion: None,
            movimiento: None,
        }
    }

    /// @brief Indica si la capa solo usa propiedades compatibles con formatos 1 y 2.
    /// @return `true` cuando `modo` es `Normal` y no tiene recorte, carpeta ni exposición.
    #[must_use]
    pub fn es_basica(&self) -> bool {
        self.modo == ModoMezcla::Normal
            && !self.bloqueada
            && !self.recortar
            && self.carpeta.is_none()
            && self.exposicion.is_none()
            && self.deformacion.is_none()
            && self.movimiento.is_none()
    }

    /// @brief Comprueba si la capa está expuesta en el fotograma dado.
    /// @param fotograma Índice de fotograma.
    /// @return `true` si no tiene exposición o si `fotograma` pertenece al rango.
    #[must_use]
    pub fn activa_en_fotograma(&self, fotograma: u32) -> bool {
        self.movimiento
            .as_ref()
            .is_none_or(|m| (u32::from(m.inicio)..=u32::from(m.fin)).contains(&fotograma))
            && self.exposicion.is_none_or(|e| e.contiene(fotograma))
    }
}

/// @brief Pila no vacía de capas ordenadas de fondo a frente con una capa activa válida.
#[derive(Clone, PartialEq, Eq)]
pub struct Capas {
    pub(super) lista: Vec<EntradaCapa>,
    activa: usize,
}

/// @brief Operación reversible aplicable sobre la capa activa.
#[derive(Clone)]
pub enum AccionCapa {
    /// @brief Inserta una capa transparente encima de la activa.
    Crear,
    /// @brief Inserta los píxeles importados como una capa nueva.
    Importar(Capa),
    /// @brief Duplica la capa activa compartiendo bloques hasta la primera escritura.
    Duplicar,
    /// @brief Elimina la capa activa conservando al menos una.
    Eliminar,
    /// @brief Desplaza la capa activa una posición hacia el frente.
    Subir,
    /// @brief Desplaza la capa activa una posición hacia el fondo.
    Bajar,
    /// @brief Invierte la visibilidad de la capa activa.
    AlternarVisibilidad,
    /// @brief Alterna la protección de edición.
    AlternarBloqueo,
    /// @brief Asigna el factor de opacidad en `[0, 255]`.
    CambiarOpacidad(u8),
    /// @brief Cambia el modo de mezcla de la capa activa.
    CambiarModo(ModoMezcla),
    /// @brief Activa o desactiva la máscara de recorte sobre la capa base inferior.
    AlternarRecorte,
    /// @brief Asigna o retira la carpeta de agrupación de la capa activa.
    AsignarCarpeta(Option<IdCarpeta>),
    /// @brief Asigna o retira el rango de exposición de la capa activa.
    CambiarExposicion(Option<Exposicion>),
    /// @brief Sustituye o quita la pose.
    Deformar(Option<Deformacion>),
    /// @brief Enlaza o quita el camino de la capa activa.
    Enlazar(Option<Movimiento>),
    /// @brief Fija el resultado del renderizador.
    Rasterizar(Capa),
    /// @brief Alterna la visibilidad de todas las capas pertenecientes a `IdCarpeta`.
    AlternarVisibilidadCarpeta(IdCarpeta),
}

/// @brief Delta concreto de una edición de capas para deshacer y rehacer.
enum Cambio {
    Insertar(IdCapa, bool),
    Importar(EntradaCapa),
    Eliminar(EntradaCapa),
    Mover(usize),
    Visibilidad,
    Bloqueo,
    Opacidad(u8, u8),
    Modo(ModoMezcla, ModoMezcla),
    Recorte,
    Carpeta(Option<IdCarpeta>, Option<IdCarpeta>),
    Exposicion(Option<Exposicion>, Option<Exposicion>),
    Deformar(Option<Deformacion>, Option<Deformacion>),
    Enlazar(Option<Movimiento>, Option<Movimiento>),
    Rasterizar(Deformacion, Capa, Capa),
    VisibilidadCarpeta(Vec<(usize, bool)>, bool),
}

/// @brief Edición validada lista para ejecutarse en ambos sentidos del historial.
pub(super) struct Edicion {
    posicion: usize,
    cambio: Cambio,
}

impl Capas {
    /// @brief Crea la pila inicial con una capa visible al 100 % y `IdCapa(1)`.
    /// @param pixeles Capa base del fotograma.
    /// @return Colección inicializada.
    pub fn inicial(pixeles: Capa) -> Self {
        Self {
            lista: vec![EntradaCapa::nueva(IdCapa(1), pixeles)],
            activa: 0,
        }
    }

    /// @brief Reconstruye una pila validando unicidad de identificadores, selección y dimensiones.
    /// @param lista Capas ordenadas de fondo a frente (`1..=MAX_CAPAS`).
    /// @param id Identificador de la capa activa.
    /// @return `Ok(Capas)` o `Error::CapaInvalida`.
    pub fn reconstruir(lista: Vec<EntradaCapa>, id: IdCapa) -> Result<Self, Error> {
        if lista.len() > MAX_CAPAS {
            return Err(Error::CapaInvalida);
        }
        let activa = lista
            .iter()
            .position(|c| c.id == id)
            .ok_or(Error::CapaInvalida)?;
        for (i, capa) in lista.iter().enumerate() {
            if capa.id.0 == 0
                || capa.id.0 == u32::MAX
                || capa.carpeta.is_some_and(|c| c.0 == 0 || c.0 == u32::MAX)
                || (capa.movimiento.is_some() && (capa.recortar || capa.exposicion.is_some()))
                || capa.pixeles.dimensiones() != lista[activa].pixeles.dimensiones()
                || capa
                    .deformacion
                    .as_ref()
                    .is_some_and(|p| p.dimensiones() != capa.pixeles.dimensiones())
                || lista[..i].iter().any(|c| c.id == capa.id)
            {
                return Err(Error::CapaInvalida);
            }
        }
        Ok(Self { lista, activa })
    }

    /// @brief Devuelve las capas en orden de composición, de fondo a frente.
    /// @return Porción inmutable de entradas de capa.
    pub fn lista(&self) -> &[EntradaCapa] {
        &self.lista
    }

    /// @brief Devuelve la capa activa que recibe los trazos.
    /// @return Referencia a la entrada activa.
    pub fn activa(&self) -> &EntradaCapa {
        &self.lista[self.activa]
    }

    /// @brief Devuelve las dimensiones comunes en píxeles de todas las capas.
    /// @return Dimensiones del fotograma.
    pub fn dimensiones(&self) -> Dimensiones {
        self.activa().pixeles.dimensiones()
    }

    /// @brief Devuelve acceso mutable a los píxeles de la capa activa.
    /// @return Referencia mutable a `Capa`.
    pub(super) fn editar(&mut self) -> &mut Capa {
        &mut self.lista[self.activa].pixeles
    }

    /// @brief Selecciona la capa con identificador `id`.
    /// @param id Identificador de la capa objetivo.
    /// @return `Ok(())` o `Error::CapaInvalida`.
    pub(super) fn seleccionar(&mut self, id: IdCapa) -> Result<(), Error> {
        self.preparar_edicion(id, 0)
    }

    /// @brief Selecciona una capa y reserva entradas de bloque adicionales antes de editar.
    /// @param id Identificador de la capa objetivo.
    /// @param adicionales Bloques nuevos a reservar en su mapa.
    /// @return `Ok(())` o `Error::CapaInvalida` / `Error::SinMemoria`.
    pub(super) fn preparar_edicion(&mut self, id: IdCapa, adicionales: usize) -> Result<(), Error> {
        let posicion = self
            .lista
            .iter()
            .position(|c| c.id == id)
            .ok_or(Error::CapaInvalida)?;
        self.lista[posicion]
            .pixeles
            .bloques
            .try_reserve(adicionales)
            .map_err(|_| Error::SinMemoria)?;
        self.activa = posicion;
        Ok(())
    }

    /// @brief Valida una acción sobre la capa activa y construye su edición reversible.
    /// @param accion Acción solicitada.
    /// @param serie Último identificador de capa emitido en el documento.
    /// @return `Ok(Some(Edicion))`, `Ok(None)` si no produce cambio, o `Error::CapaInvalida`.
    pub(super) fn preparar(
        &self,
        accion: AccionCapa,
        serie: u32,
    ) -> Result<Option<Edicion>, Error> {
        let posicion = self.activa;
        let capa = self.activa();
        if capa.bloqueada
            && matches!(
                accion,
                AccionCapa::Deformar(_) | AccionCapa::Rasterizar(_) | AccionCapa::Enlazar(_)
            )
        {
            return Err(Error::CapaInvalida);
        }
        let cambio = match accion {
            AccionCapa::Crear | AccionCapa::Duplicar
                if self.lista.len() < MAX_CAPAS && serie < u32::MAX - 1 =>
            {
                Cambio::Insertar(IdCapa(serie + 1), matches!(accion, AccionCapa::Duplicar))
            }
            AccionCapa::Importar(pixeles)
                if self.lista.len() < MAX_CAPAS
                    && serie < u32::MAX - 1
                    && pixeles.dimensiones() == capa.pixeles.dimensiones() =>
            {
                Cambio::Importar(EntradaCapa::nueva(IdCapa(serie + 1), pixeles))
            }
            AccionCapa::Eliminar if self.lista.len() > 1 => Cambio::Eliminar(capa.clone()),
            AccionCapa::Subir if posicion + 1 < self.lista.len() => Cambio::Mover(posicion + 1),
            AccionCapa::Bajar if posicion > 0 => Cambio::Mover(posicion - 1),
            AccionCapa::AlternarVisibilidad => Cambio::Visibilidad,
            AccionCapa::AlternarBloqueo => Cambio::Bloqueo,
            AccionCapa::CambiarOpacidad(valor) if valor == capa.opacidad => return Ok(None),
            AccionCapa::CambiarOpacidad(valor) => Cambio::Opacidad(capa.opacidad, valor),
            AccionCapa::CambiarModo(modo) if modo == capa.modo => return Ok(None),
            AccionCapa::CambiarModo(modo) => Cambio::Modo(capa.modo, modo),
            AccionCapa::AlternarRecorte if capa.movimiento.is_none() => Cambio::Recorte,
            AccionCapa::AsignarCarpeta(carpeta)
                if carpeta.is_some_and(|c| c.0 == 0 || c.0 == u32::MAX) =>
            {
                return Err(Error::CapaInvalida);
            }
            AccionCapa::AsignarCarpeta(carpeta) if carpeta == capa.carpeta => return Ok(None),
            AccionCapa::AsignarCarpeta(carpeta) => Cambio::Carpeta(capa.carpeta, carpeta),
            AccionCapa::Enlazar(m) if m == capa.movimiento => return Ok(None),
            AccionCapa::Enlazar(m) if !capa.recortar && capa.exposicion.is_none() => {
                Cambio::Enlazar(capa.movimiento.clone(), m)
            }
            AccionCapa::Deformar(p) if p == capa.deformacion => return Ok(None),
            AccionCapa::Deformar(p)
                if capa.visible
                    && capa.movimiento.is_none()
                    && p.as_ref()
                        .is_none_or(|v| v.dimensiones() == capa.pixeles.dimensiones()) =>
            {
                Cambio::Deformar(capa.deformacion.clone(), p)
            }
            AccionCapa::Rasterizar(c)
                if capa.visible
                    && capa.movimiento.is_none()
                    && c.dimensiones() == capa.pixeles.dimensiones() =>
            {
                Cambio::Rasterizar(
                    capa.deformacion.clone().ok_or(Error::CapaInvalida)?,
                    capa.pixeles.clone(),
                    c,
                )
            }
            AccionCapa::CambiarExposicion(exp) if exp == capa.exposicion => return Ok(None),
            AccionCapa::CambiarExposicion(exp) if capa.movimiento.is_none() => {
                Cambio::Exposicion(capa.exposicion, exp)
            }
            AccionCapa::AlternarVisibilidadCarpeta(id) => {
                let afectadas: Vec<(usize, bool)> = self
                    .lista
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.carpeta == Some(id))
                    .map(|(idx, c)| (idx, c.visible))
                    .collect();
                if afectadas.is_empty() {
                    return Err(Error::CapaInvalida);
                }
                let objetivo = !afectadas.iter().any(|(_, visible)| *visible);
                Cambio::VisibilidadCarpeta(afectadas, objetivo)
            }
            _ => return Err(Error::CapaInvalida),
        };
        Ok(Some(Edicion { posicion, cambio }))
    }
}

impl Edicion {
    /// @brief Calcula el coste en bytes de conservar la edición en el historial.
    /// @return Tamaño estimado en bytes.
    pub(super) fn memoria_bytes(&self) -> usize {
        size_of::<Self>()
            + match &self.cambio {
                Cambio::Enlazar(a, b) => a.iter().chain(b).map(Movimiento::memoria_bytes).sum(),
                Cambio::Deformar(a, b) => a.iter().chain(b).map(|p| size_of_val(p.cambios())).sum(),
                Cambio::Rasterizar(p, a, b) => {
                    size_of_val(p.cambios())
                        + (a.contar_bloques() + b.contar_bloques()) * BYTES_BLOQUE
                }
                Cambio::Eliminar(capa) | Cambio::Importar(capa) => {
                    capa.deformacion
                        .as_ref()
                        .map_or(0, |p| size_of_val(p.cambios()))
                        + capa
                            .movimiento
                            .as_ref()
                            .map_or(0, Movimiento::memoria_bytes)
                        + capa.pixeles.contar_bloques() * BYTES_BLOQUE
                }
                Cambio::VisibilidadCarpeta(lista, _) => {
                    lista.capacity() * size_of::<(usize, bool)>()
                }
                _ => 0,
            }
    }

    /// @brief Ejecuta o revierte la edición sobre la colección de capas.
    /// @param capas Colección destino.
    /// @param avanzar `true` para aplicar/rehacer, `false` para deshacer.
    /// @return `Ok(())` o `Error::SinMemoria`.
    pub(super) fn aplicar(&self, capas: &mut Capas, avanzar: bool) -> Result<(), Error> {
        let i = self.posicion;
        let lista = &mut capas.lista;
        capas.activa = match &self.cambio {
            Cambio::Insertar(id, duplicar) => {
                if avanzar {
                    lista.try_reserve(1).map_err(|_| Error::SinMemoria)?;
                    let nueva = if *duplicar {
                        EntradaCapa {
                            id: *id,
                            movimiento: None,
                            ..lista[i].clone()
                        }
                    } else {
                        EntradaCapa::nueva(*id, Capa::crear(lista[i].pixeles.dimensiones()))
                    };
                    lista.insert(i + 1, nueva);
                    i + 1
                } else {
                    lista.remove(i + 1);
                    i
                }
            }
            Cambio::Importar(capa) => {
                if avanzar {
                    lista.try_reserve(1).map_err(|_| Error::SinMemoria)?;
                    lista.insert(i + 1, capa.clone());
                    i + 1
                } else {
                    lista.remove(i + 1);
                    i
                }
            }
            Cambio::Eliminar(capa) => {
                if avanzar {
                    lista.remove(i);
                    i.min(lista.len() - 1)
                } else {
                    lista.try_reserve(1).map_err(|_| Error::SinMemoria)?;
                    lista.insert(i, capa.clone());
                    i
                }
            }
            Cambio::Mover(j) => {
                lista.swap(i, *j);
                if avanzar { *j } else { i }
            }
            Cambio::Visibilidad => {
                lista[i].visible = !lista[i].visible;
                i
            }
            Cambio::Bloqueo => {
                lista[i].bloqueada = !lista[i].bloqueada;
                i
            }
            Cambio::Opacidad(antes, despues) => {
                lista[i].opacidad = if avanzar { *despues } else { *antes };
                i
            }
            Cambio::Modo(antes, despues) => {
                lista[i].modo = if avanzar { *despues } else { *antes };
                i
            }
            Cambio::Recorte => {
                lista[i].recortar = !lista[i].recortar;
                i
            }
            Cambio::Carpeta(antes, despues) => {
                lista[i].carpeta = if avanzar { *despues } else { *antes };
                i
            }
            Cambio::Enlazar(a, b) => {
                lista[i].movimiento = if avanzar { b } else { a }.clone();
                i
            }
            Cambio::Deformar(a, b) => {
                lista[i].deformacion = if avanzar { b } else { a }.clone();
                i
            }
            Cambio::Rasterizar(p, a, b) => {
                lista[i].deformacion = (!avanzar).then(|| p.clone());
                lista[i].pixeles = if avanzar { b } else { a }.clone();
                i
            }
            Cambio::Exposicion(antes, despues) => {
                lista[i].exposicion = if avanzar { *despues } else { *antes };
                i
            }
            Cambio::VisibilidadCarpeta(afectadas, objetivo) => {
                for &(idx, previa) in afectadas {
                    lista[idx].visible = if avanzar { *objetivo } else { previa };
                }
                i
            }
        };
        Ok(())
    }
    /// @brief Devuelve la nueva serie de capa si la edición inserta una entrada.
    /// @return `Some(serie)` en inserciones o `None` en el resto.
    pub(super) fn nueva_serie(&self) -> Option<u32> {
        match &self.cambio {
            Cambio::Insertar(id, _) => Some(id.0),
            Cambio::Importar(capa) => Some(capa.id.0),
            _ => None,
        }
    }
}
