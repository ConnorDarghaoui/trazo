#![forbid(unsafe_code)]
//! @file lib.rs
//! @brief Adaptador CPU de referencia para composición de capas RGBA8.
mod warp;

use trazo_core::{
    Capa, Capas, Documento, Error, IdFotograma, LADO_BLOQUE_PX, MAX_PISTAS, ModoMezcla, Pixel,
    Renderizador,
};

type Pistas<'a> = [Option<(&'a Capas, Option<&'a [Pixel]>)>; MAX_PISTAS as usize];

/// @brief Motor de composición por CPU en sRGB recto sin conversión de color.
pub struct MotorCpu;
impl Renderizador for MotorCpu {
    fn representar_fila(&self, capa: &Capa, y: u32, fila: &mut [Pixel]) -> Result<(), Error> {
        capa.copiar_fila(y, fila)
    }
}

/// @brief División exacta con redondeo `(x + 127) / 255` en `[0, 65_025]` sin `DIV`.
#[inline]
const fn div255(x: u32) -> u32 {
    let t = x + 128;
    (t + (t >> 8)) >> 8
}

/// @brief División exacta con redondeo `(x + 127) / 255` en `[0, 130_050]` por recíproco fijo.
#[inline]
const fn div255_amplio(x: u32) -> u32 {
    ((((x as u64) + 127) * 0x8080_8081) >> 39) as u32
}

/// @brief Calcula el canal mezclado `B(cb, cs)` en `[0, 255]` según `modo`.
/// @param cb Canal de fondo en `[0, 255]`.
/// @param cs Canal de frente en `[0, 255]`.
/// @param modo Modo de mezcla separable.
/// @return Valor del canal mezclado en `[0, 255]`.
#[inline]
fn mezclar_canal(cb: u32, cs: u32, modo: ModoMezcla) -> u32 {
    match modo {
        ModoMezcla::Normal => cs,
        ModoMezcla::Multiplicar => div255(cb * cs),
        ModoMezcla::Trama => 255 - div255((255 - cb) * (255 - cs)),
        ModoMezcla::Superponer => {
            if cb * 2 <= 255 {
                div255_amplio(2 * cb * cs)
            } else {
                255 - div255_amplio(2 * (255 - cb) * (255 - cs))
            }
        }
        ModoMezcla::Oscurecer => cb.min(cs),
        ModoMezcla::Aclarar => cb.max(cs),
        ModoMezcla::Diferencia => cb.abs_diff(cs),
        ModoMezcla::Exclusion => cb + cs - div255_amplio(2 * cb * cs),
    }
}

/// @brief Divide un numerador entero por un recíproco f64 conservando el piso exacto.
#[inline]
fn dividir(numerador: u32, inverso: f64) -> u8 {
    // En [0, 256), el error es menor que 1e-9 y la distancia al próximo entero
    // para cocientes no enteros es al menos 1/65025.
    (f64::from(numerador) * inverso + 1e-9) as u8
}

fn resolver_pistas<'a>(
    doc: &'a Documento,
    tiempo: usize,
    previa: Option<(IdFotograma, &'a [Pixel])>,
) -> Result<Pistas<'a>, Error> {
    let mut pistas = [None; MAX_PISTAS as usize];
    for (pista, entrada) in (0..doc.pistas()).zip(pistas.iter_mut()) {
        if doc.visible(pista)
            && let Some(id) = doc.en_tiempo(pista, tiempo)
        {
            let vista = previa.filter(|(activo, _)| *activo == id).map(|(_, p)| p);
            *entrada = Some((doc.capas(id)?, vista));
        }
    }
    Ok(pistas)
}

/// @brief Mezcla `frente` sobre `fondo` en sRGB recto redondeando al entero más cercano.
/// @param fondo Píxel destino acumulado in situ.
/// @param frente Píxel superior a componer.
#[inline]
fn mezclar<const RECIPROCO: bool>(fondo: &mut Pixel, frente: Pixel) {
    match frente[3] {
        0 => return,
        255 => {
            *fondo = frente;
            return;
        }
        _ if fondo[3] == 0 => {
            *fondo = frente;
            return;
        }
        _ if fondo[3] == 255 => {
            // Identidad exacta cuando fondo es opaco: suma == 255^2, cero instrucciones DIV.
            let alfa = u32::from(frente[3]);
            let inv = 255 - alfa;
            for i in 0..3 {
                fondo[i] = div255(u32::from(frente[i]) * alfa + u32::from(fondo[i]) * inv)
                    .to_le_bytes()[0];
            }
            return;
        }
        _ => {}
    }
    let alfa = u32::from(frente[3]);
    let a = alfa * 255;
    let b = u32::from(fondo[3]) * (255 - alfa);
    let suma = a + b;
    let inverso = if RECIPROCO {
        1.0 / f64::from(suma)
    } else {
        0.0
    };
    for i in 0..3 {
        let numerador = u32::from(frente[i]) * a + u32::from(fondo[i]) * b + suma / 2;
        fondo[i] = if RECIPROCO {
            dividir(numerador, inverso)
        } else {
            (numerador / suma) as u8
        };
    }
    fondo[3] = div255(suma).to_le_bytes()[0];
}

/// @brief Compone `frente` sobre `fondo` aplicando `modo` según Porter-Duff `source-over`.
/// @param fondo Píxel destino acumulado in situ.
/// @param frente Píxel superior a componer.
/// @param modo Modo de mezcla separable.
#[inline]
fn mezclar_modo(fondo: &mut Pixel, frente: Pixel, modo: ModoMezcla) {
    if modo == ModoMezcla::Normal {
        mezclar::<true>(fondo, frente);
        return;
    }
    if frente[3] == 0 {
        return;
    }
    if fondo[3] == 0 {
        *fondo = frente;
        return;
    }
    let as_ = u32::from(frente[3]);
    let ab = u32::from(fondo[3]);
    let ws = as_ * (255 - ab);
    let wb = ab * (255 - as_);
    let wm = ab * as_;
    let denom = ws + wb + wm;
    let inverso = 1.0 / f64::from(denom);
    for i in 0..3 {
        let cb = u32::from(fondo[i]);
        let cs = u32::from(frente[i]);
        let mezclado = mezclar_canal(cb, cs, modo);
        fondo[i] = dividir(cs * ws + cb * wb + mezclado * wm + denom / 2, inverso);
    }
    fondo[3] = div255(denom).to_le_bytes()[0];
}

impl MotorCpu {
    /// @brief Compone capas de fondo a frente sobre transparencia en el búfer `destino`.
    /// @param capas Lista no vacía de capas con dimensiones idénticas.
    /// @param destino Búfer RGBA8 de longitud exacta `ancho * alto`.
    /// @return `Ok(())` o `Error::DimensionInvalida` / `Error::LongitudInvalida`.
    pub fn componer(&self, capas: &[&Capa], destino: &mut [Pixel]) -> Result<(), Error> {
        let dimensiones = capas.first().ok_or(Error::DimensionInvalida)?.dimensiones();
        if capas.iter().any(|c| c.dimensiones() != dimensiones) {
            return Err(Error::DimensionInvalida);
        }
        let cantidad = usize::try_from(dimensiones.ancho_px() * dimensiones.alto_px())
            .map_err(|_| Error::DimensionInvalida)?;
        if destino.len() != cantidad {
            return Err(Error::LongitudInvalida);
        }
        destino.fill([0; 4]);
        for capa in capas {
            capa.recorrer_segmentos(|inicio, segmento| {
                for (fondo, &frente) in destino[inicio..].iter_mut().zip(segmento) {
                    mezclar::<true>(fondo, frente);
                }
            })?;
        }
        Ok(())
    }

    /// @brief Compone un rectángulo del lienzo sustituyendo la capa activa por `previa`.
    /// @param capas Pila de capas del fotograma en orden de composición.
    /// @param previa Búfer RGBA8 completo con la vista previa de la capa activa.
    /// @param origen Coordenadas `[x, y]` de la esquina superior izquierda en píxeles.
    /// @param tamano Tamaño `[ancho, alto]` de la región en píxeles (> 0).
    /// @return Vector RGBA8 de longitud `ancho * alto` o `Error`.
    pub fn componer_region(
        &self,
        capas: &Capas,
        previa: &[Pixel],
        origen: [usize; 2],
        tamano: [usize; 2],
    ) -> Result<Vec<Pixel>, Error> {
        self.componer_fotograma(capas, Some(previa), 0, origen, tamano)
    }

    /// @brief Compone las capas expuestas en `salida`, reutilizando búferes auxiliares.
    #[allow(clippy::too_many_arguments)]
    fn componer_fotograma_en(
        &self,
        capas: &Capas,
        previa: Option<&[Pixel]>,
        indice: u32,
        [x, y]: [usize; 2],
        [ancho, alto]: [usize; 2],
        salida: &mut Vec<Pixel>,
        base_alfa: &mut Vec<u8>,
        deformado: &mut Vec<Pixel>,
    ) -> Result<(), Error> {
        let dimensiones = capas.dimensiones();
        let columnas =
            usize::try_from(dimensiones.ancho_px()).map_err(|_| Error::DimensionInvalida)?;
        let filas = usize::try_from(dimensiones.alto_px()).map_err(|_| Error::DimensionInvalida)?;
        if previa.is_some_and(|p| p.len() != columnas * filas)
            || ancho == 0
            || alto == 0
            || x.checked_add(ancho).is_none_or(|n| n > columnas)
            || y.checked_add(alto).is_none_or(|n| n > filas)
        {
            return Err(Error::LongitudInvalida);
        }
        let pixeles_region = ancho * alto;
        salida.clear();
        salida
            .try_reserve_exact(pixeles_region)
            .map_err(|_| Error::SinMemoria)?;
        salida.resize(pixeles_region, [0; 4]);
        let usa_recorte = capas
            .lista()
            .iter()
            .any(|c| c.visible && c.activa_en_fotograma(indice) && c.opacidad > 0 && c.recortar);
        if usa_recorte {
            base_alfa.clear();
            base_alfa
                .try_reserve_exact(pixeles_region)
                .map_err(|_| Error::SinMemoria)?;
            base_alfa.resize(pixeles_region, 0u8);
        }
        let mut hay_base = false;
        let lado = usize::try_from(LADO_BLOQUE_PX).map_err(|_| Error::DimensionInvalida)?;
        for entrada in capas
            .lista()
            .iter()
            .filter(|c| c.visible && c.activa_en_fotograma(indice) && c.opacidad > 0)
        {
            let actualizar_base = !entrada.recortar && usa_recorte;
            if actualizar_base {
                base_alfa.fill(0);
                hay_base = true;
            }
            let aplicar_recorte = entrada.recortar && hay_base;
            let modo = entrada.modo;
            let opacidad = entrada.opacidad;
            let ruta_rapida = modo == ModoMezcla::Normal
                && opacidad == 255
                && !actualizar_base
                && !aplicar_recorte;
            let mut componer = |inicio: usize, origen: &[Pixel]| {
                if ruta_rapida {
                    for (fondo, &frente) in salida[inicio..].iter_mut().zip(origen) {
                        mezclar::<true>(fondo, frente);
                    }
                    return;
                }
                let op = u32::from(opacidad);
                for (offset, mut frente) in origen.iter().copied().enumerate() {
                    let idx = inicio + offset;
                    let mut alfa = if opacidad == 255 {
                        frente[3]
                    } else {
                        div255(u32::from(frente[3]) * op).to_le_bytes()[0]
                    };
                    if actualizar_base {
                        base_alfa[idx] = alfa;
                    }
                    if aplicar_recorte {
                        alfa = div255(u32::from(alfa) * u32::from(base_alfa[idx])).to_le_bytes()[0];
                    }
                    frente[3] = alfa;
                    mezclar_modo(&mut salida[idx], frente, modo);
                }
            };
            if entrada.id == capas.activa().id
                && let Some(previa) = previa
            {
                for fila in 0..alto {
                    let inicio = (y + fila) * columnas + x;
                    componer(fila * ancho, &previa[inicio..inicio + ancho]);
                }
                continue;
            }
            if let Some(pose) = &entrada.deformacion {
                self.deformar_en(&entrada.pixeles, pose, [x, y], [ancho, alto], deformado)?;
                componer(0, deformado);
                continue;
            }
            for ((bx, by), bloque) in entrada.pixeles.bloques() {
                let izquierda = usize::try_from(bx).map_err(|_| Error::DimensionInvalida)? * lado;
                let arriba = usize::try_from(by).map_err(|_| Error::DimensionInvalida)? * lado;
                let desde = x.max(izquierda);
                let hasta = (x + ancho).min(izquierda + lado);
                if desde >= hasta {
                    continue;
                }
                for fila in y.max(arriba)..(y + alto).min(arriba + lado) {
                    let inicio = (fila - arriba) * lado + (desde - izquierda);
                    componer(
                        (fila - y) * ancho + (desde - x),
                        &bloque[inicio..inicio + (hasta - desde)],
                    );
                }
            }
        }
        Ok(())
    }

    /// @brief Compone las capas expuestas, con vista previa opcional.
    /// @param indice Posición desde cero.
    /// @return Región RGBA8 sin guías.
    pub fn componer_fotograma(
        &self,
        capas: &Capas,
        previa: Option<&[Pixel]>,
        indice: u32,
        origen: [usize; 2],
        tamano: [usize; 2],
    ) -> Result<Vec<Pixel>, Error> {
        let mut salida = Vec::new();
        let mut base_alfa = Vec::new();
        let mut deformado = Vec::new();
        self.componer_fotograma_en(
            capas,
            previa,
            indice,
            origen,
            tamano,
            &mut salida,
            &mut base_alfa,
            &mut deformado,
        )?;
        Ok(salida)
    }
}

impl MotorCpu {
    /// @brief Compone las pistas visibles en `salida` reutilizando búferes temporales.
    #[allow(clippy::too_many_arguments)]
    fn componer_pistas_en(
        &self,
        doc: &Documento,
        tiempo: usize,
        pistas: &Pistas<'_>,
        origen: [usize; 2],
        tamano: [usize; 2],
        salida: &mut Vec<Pixel>,
        frente: &mut Vec<Pixel>,
        base_alfa: &mut Vec<u8>,
        deformado: &mut Vec<Pixel>,
    ) -> Result<(), Error> {
        let indice = u32::try_from(tiempo).map_err(|_| Error::DatosInvalidos)?;
        let mut tiene_salida = false;
        for &(capas, vista) in pistas.iter().flatten() {
            if !tiene_salida {
                self.componer_fotograma_en(
                    capas, vista, indice, origen, tamano, salida, base_alfa, deformado,
                )?;
                tiene_salida = true;
            } else {
                self.componer_fotograma_en(
                    capas, vista, indice, origen, tamano, frente, base_alfa, deformado,
                )?;
                for (f, &p) in salida.iter_mut().zip(frente.iter()) {
                    mezclar::<true>(f, p);
                }
            }
        }
        if tiene_salida {
            return Ok(());
        }
        let d = doc.capas(doc.primero())?.dimensiones();
        let [w, h] = tamano;
        if w == 0
            || h == 0
            || origen[0].saturating_add(w) > d.ancho_px() as usize
            || origen[1].saturating_add(h) > d.alto_px() as usize
        {
            return Err(Error::LongitudInvalida);
        }
        let total = w * h;
        salida.clear();
        salida
            .try_reserve_exact(total)
            .map_err(|_| Error::SinMemoria)?;
        salida.resize(total, [0; 4]);
        Ok(())
    }

    /// @brief Compone las pistas visibles sin reservar un lienzo por canal.
    /// @param previa Vista previa exclusiva del dibujo activo.
    /// @return Rectángulo RGBA8 en orden de fondo a frente.
    pub fn componer_pistas(
        &self,
        doc: &Documento,
        tiempo: usize,
        previa: Option<(IdFotograma, &[Pixel])>,
        origen: [usize; 2],
        tamano: [usize; 2],
    ) -> Result<Vec<Pixel>, Error> {
        let mut salida = Vec::new();
        let mut frente = Vec::new();
        let mut base_alfa = Vec::new();
        let mut deformado = Vec::new();
        self.componer_pistas_en(
            doc,
            tiempo,
            &resolver_pistas(doc, tiempo, previa)?,
            origen,
            tamano,
            &mut salida,
            &mut frente,
            &mut base_alfa,
            &mut deformado,
        )?;
        Ok(salida)
    }

    /// @brief Compone el instante y, opcionalmente, el anterior por franjas reutilizando búferes.
    /// @param tiempo Posición del cabezal desde cero.
    /// @return Región RGBA8 para presentar, sin alterar las capas.
    pub fn presentar_tiempo(
        &self,
        doc: &Documento,
        tiempo: usize,
        previa: Option<(IdFotograma, &[Pixel])>,
        origen: [usize; 2],
        tamano: [usize; 2],
        cebolla: bool,
    ) -> Result<Vec<Pixel>, Error> {
        let mut datos = Vec::new();
        let mut frente = Vec::new();
        let mut base_alfa = Vec::new();
        let mut deformado = Vec::new();
        self.componer_pistas_en(
            doc,
            tiempo,
            &resolver_pistas(doc, tiempo, previa)?,
            origen,
            tamano,
            &mut datos,
            &mut frente,
            &mut base_alfa,
            &mut deformado,
        )?;
        if cebolla && tiempo > 0 {
            let [ancho, alto] = tamano;
            let mut anterior = Vec::new();
            let pistas = resolver_pistas(doc, tiempo - 1, None)?;
            for fila in (0..alto).step_by(32) {
                let filas = (alto - fila).min(32);
                self.componer_pistas_en(
                    doc,
                    tiempo - 1,
                    &pistas,
                    [origen[0], origen[1] + fila],
                    [ancho, filas],
                    &mut anterior,
                    &mut frente,
                    &mut base_alfa,
                    &mut deformado,
                )?;
                aplicar_cebolla(&mut datos[fila * ancho..(fila + filas) * ancho], &anterior)?;
            }
        }
        Ok(datos)
    }

    /// @brief Reduce por área en alfa premultiplicado para conservar líneas finas.
    pub fn miniatura(&self, capas: &Capas, tiempo: u32) -> Result<Vec<Pixel>, Error> {
        let d = capas.dimensiones();
        let (ancho, alto) = (d.ancho_px() as usize, d.alto_px() as usize);
        if (ancho, alto) != (512, 320) {
            return Err(Error::DimensionInvalida);
        }
        let mut salida = Vec::with_capacity(32 * 20);
        let mut franja = Vec::new();
        let mut base_alfa = Vec::new();
        let mut deformado = Vec::new();
        for y in (0..alto).step_by(16) {
            self.componer_fotograma_en(
                capas,
                None,
                tiempo,
                [0, y],
                [ancho, 16],
                &mut franja,
                &mut base_alfa,
                &mut deformado,
            )?;
            for x in (0..ancho).step_by(16) {
                let mut rgb = [0u32; 3];
                let mut alfa = 0;
                for fila in franja.chunks_exact(ancho) {
                    for pixel in &fila[x..x + 16] {
                        let a = u32::from(pixel[3]);
                        alfa += a;
                        for i in 0..3 {
                            rgb[i] += u32::from(pixel[i]) * a;
                        }
                    }
                }
                let [r, g, b] = rgb.map(|v| ((v + alfa / 2) / alfa.max(1)) as u8);
                salida.push([r, g, b, alfa.div_ceil(256) as u8]);
            }
        }
        Ok(salida)
    }
}

/// @brief Superpone el dibujo actual a la silueta azul del fotograma anterior.
pub fn aplicar_cebolla(actual: &mut [Pixel], anterior: &[Pixel]) -> Result<(), Error> {
    if actual.len() != anterior.len() {
        return Err(Error::LongitudInvalida);
    }
    for (pixel, anterior) in actual.iter_mut().zip(anterior) {
        if anterior[3] < 3 || pixel[3] == 255 {
            continue;
        }
        let alfa = anterior[3] / 3;
        if alfa > 0 {
            let mut fondo = [78, 136, 240, alfa];
            mezclar::<false>(&mut fondo, *pixel);
            *pixel = fondo;
        }
    }
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::{div255, div255_amplio, dividir};

    #[test]
    fn conservar_cocientes_a_ambos_lados_de_cada_entero() {
        for d in 1..=65_025 {
            let inverso = 1.0 / f64::from(d);
            for q in 0..=255 {
                let n: u32 = q * d;
                for candidato in [n.saturating_sub(1), n, n + 1] {
                    if candidato / d <= 255 {
                        assert_eq!(u32::from(dividir(candidato, inverso)), candidato / d);
                    }
                }
            }
        }
    }

    #[test]
    fn demostrar_div255_exacta_en_todo_el_dominio() {
        for x in 0..=65_025u32 {
            assert_eq!(div255(x), (x + 127) / 255, "divergencia en x={x}");
        }
        for x in 0..=130_050u32 {
            assert_eq!(div255_amplio(x), (x + 127) / 255, "divergencia en x={x}");
        }
        // Demostración de la identidad exacta sobre fondo opaco (suma == 65_025).
        for alfa in 1..255u32 {
            let a = alfa * 255;
            let b = 255 * (255 - alfa);
            let suma = a + b;
            for n in 0..=65_025u32 {
                // n = frente_i * alfa + fondo_i * (255 - alfa)
                let directo = (255 * n + suma / 2) / suma;
                assert_eq!(div255(n), directo);
            }
        }
    }
}
