#![forbid(unsafe_code)]
//! @file lib.rs
//! @brief Adaptador CPU de referencia para composición de capas RGBA8.
mod warp;

use trazo_core::{
    Capa, Capas, Dimensiones, Documento, EntradaCapa, Error, IdFotograma, LADO_BLOQUE_PX,
    MAX_PISTAS, ModoMezcla, Pixel, Renderizador,
};

type Dibujo<'a> = Option<(&'a Capas, Option<&'a [Pixel]>)>;

struct Pistas<'a> {
    dibujos: [Dibujo<'a>; MAX_PISTAS as usize],
    enlazadas: [Vec<&'a EntradaCapa>; MAX_PISTAS as usize],
}

/// @brief Motor de composición por CPU en sRGB recto sin conversión de color.
pub struct MotorCpu;

/// @brief Cantidad de fotogramas visibles a cada lado del cabezal.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Cebolla {
    /// @brief Fotogramas anteriores en azul.
    pub anteriores: u8,
    /// @brief Fotogramas futuros en naranja.
    pub futuros: u8,
}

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
        ModoMezcla::Sobreexponer => match (cb, cs) {
            (0, _) => 0,
            (_, 255) => 255,
            _ => ((255 * cb + (255 - cs) / 2) / (255 - cs)).min(255),
        },
        ModoMezcla::Subexponer => match (cb, cs) {
            (255, _) => 255,
            (_, 0) => 0,
            _ => 255 - ((255 * (255 - cb) + cs / 2) / cs).min(255),
        },
        ModoMezcla::LuzFuerte => mezclar_canal(cs, cb, ModoMezcla::Superponer),
        ModoMezcla::LuzSuave => {
            let b = f64::from(cb) / 255.;
            let s = f64::from(cs) / 255.;
            let valor = if cs <= 127 {
                b - (1. - 2. * s) * b * (1. - b)
            } else {
                let d = if cb <= 63 {
                    ((16. * b - 12.) * b + 4.) * b
                } else {
                    b.sqrt()
                };
                b + (2. * s - 1.) * (d - b)
            };
            (valor * 255.).round() as u32
        }
    }
}

/// @brief Divide un numerador entero por un recíproco f64 conservando el piso exacto.
#[inline]
fn dividir(numerador: u32, inverso: f64) -> u8 {
    // En [0, 256), el error es menor que 1e-9 y la distancia al próximo entero
    // para cocientes no enteros es al menos 1/65025.
    (f64::from(numerador) * inverso + 1e-9) as u8
}

// n < 2^24 y d <= 65025 son exactos en f32. Hasta 255,5 el error de
// redondeo (<= 2^-17) es menor que la distancia mínima 1/d a otro entero.
#[inline]
fn dividir_normal(n: u32, d: u32) -> u8 {
    (n as f32 / d as f32) as u8
}

fn resolver_pistas<'a>(
    doc: &'a Documento,
    tiempo: usize,
    previa: Option<(IdFotograma, &'a [Pixel])>,
) -> Result<Pistas<'a>, Error> {
    let mut dibujos = [None; MAX_PISTAS as usize];
    let mut enlazadas: [_; MAX_PISTAS as usize] = std::array::from_fn(|_| Vec::new());
    let indice = u32::try_from(tiempo).map_err(|_| Error::DatosInvalidos)?;
    let mut visibles = [false; MAX_PISTAS as usize];
    for (pista, entrada) in (0..doc.pistas()).zip(dibujos.iter_mut()) {
        visibles[usize::from(pista)] = doc.visible(pista);
        if visibles[usize::from(pista)]
            && let Some(id) = doc.en_tiempo(pista, tiempo)
        {
            let vista = previa.filter(|(activo, _)| *activo == id).map(|(_, p)| p);
            *entrada = Some((doc.capas(id)?, vista));
        }
    }
    for (canal, capa) in doc.capas_en_movimiento() {
        let i = usize::from(canal);
        let expuesta = capa.movimiento.as_ref().is_some_and(|m| {
            let (inicio, fin, ..) = m.datos();
            (u32::from(inicio)..=u32::from(fin)).contains(&indice)
        });
        if expuesta
            && capa.visible
            && capa.opacidad > 0
            && visibles[i]
            && !dibujos[i]
                .is_some_and(|(capas, _)| capas.lista().iter().any(|c| std::ptr::eq(c, capa)))
        {
            enlazadas[i].try_reserve(1).map_err(|_| Error::SinMemoria)?;
            enlazadas[i].push(capa);
        }
    }
    Ok(Pistas { dibujos, enlazadas })
}

/// @brief Mezcla `frente` sobre `fondo` en sRGB recto redondeando al entero más cercano.
/// @param fondo Píxel destino acumulado in situ.
/// @param frente Píxel superior a componer.
#[inline]
fn mezclar<const FLOTANTE: bool>(fondo: &mut Pixel, frente: Pixel) {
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
    for i in 0..3 {
        let numerador = u32::from(frente[i]) * a + u32::from(fondo[i]) * b + suma / 2;
        fondo[i] = if FLOTANTE {
            dividir_normal(numerador, suma)
        } else {
            (numerador / suma) as u8
        };
    }
    fondo[3] = div255(suma).to_le_bytes()[0];
}

#[inline]
fn mezclar_tramo(destino: &mut [Pixel], origen: &[Pixel]) {
    let medio = origen.len() / 2;
    if origen.len() >= 16 && origen[medio] == origen[medio + 1] {
        mezclar_grupos(destino, origen);
    } else {
        for (f, &p) in destino.iter_mut().zip(origen) {
            mezclar::<true>(f, p);
        }
    }
}

/// @brief Reutiliza una mezcla cuando los 16 pares RGBA son idénticos.
#[inline(never)]
fn mezclar_grupos(destino: &mut [Pixel], origen: &[Pixel]) {
    let (fondos, resto) = destino.as_chunks_mut::<16>();
    let (frentes, cola) = origen.as_chunks::<16>();
    for (fondo, frente) in fondos.iter_mut().zip(frentes) {
        if frente[1..] == frente[..15] {
            match frente[0][3] {
                0 => continue,
                255 => {
                    fondo.fill(frente[0]);
                    continue;
                }
                _ if fondo[1..] == fondo[..15] => {
                    let mut pixel = fondo[0];
                    mezclar::<true>(&mut pixel, frente[0]);
                    fondo.fill(pixel);
                    continue;
                }
                _ => {}
            }
        }
        for (f, &p) in fondo.iter_mut().zip(frente) {
            mezclar::<true>(f, p);
        }
    }
    for (f, &p) in resto.iter_mut().zip(cola) {
        mezclar::<true>(f, p);
    }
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
    if ab == 255 {
        // Identidad exacta: (255*N + 32512) / 65025 == (N + 127) / 255 == div255(N).
        if as_ == 255 {
            for i in 0..3 {
                fondo[i] =
                    mezclar_canal(u32::from(fondo[i]), u32::from(frente[i]), modo).to_le_bytes()[0];
            }
        } else {
            let inv = 255 - as_;
            for i in 0..3 {
                let cb = u32::from(fondo[i]);
                let mezclado = mezclar_canal(cb, u32::from(frente[i]), modo);
                fondo[i] = div255(cb * inv + mezclado * as_).to_le_bytes()[0];
            }
        }
        return;
    }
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
                mezclar_tramo(&mut destino[inicio..inicio + segmento.len()], segmento);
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
        dimensiones: Dimensiones,
        dibujo: Dibujo<'_>,
        enlazadas: &[&EntradaCapa],
        indice: u32,
        [x, y]: [usize; 2],
        [ancho, alto]: [usize; 2],
        salida: &mut Vec<Pixel>,
        base_alfa: &mut Vec<u8>,
        deformado: &mut Vec<Pixel>,
    ) -> Result<(), Error> {
        let previa = dibujo.and_then(|(_, previa)| previa);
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
        let capas = dibujo
            .into_iter()
            .flat_map(|(c, _)| c.lista())
            .chain(enlazadas.iter().copied());
        let activas =
            capas.filter(|c| c.visible && c.activa_en_fotograma(indice) && c.opacidad > 0);
        let usa_recorte = activas.clone().any(|c| c.recortar);
        if usa_recorte {
            base_alfa.clear();
            base_alfa
                .try_reserve_exact(pixeles_region)
                .map_err(|_| Error::SinMemoria)?;
            base_alfa.resize(pixeles_region, 0u8);
        }
        let mut hay_base = false;
        let lado = usize::try_from(LADO_BLOQUE_PX).map_err(|_| Error::DimensionInvalida)?;
        for entrada in activas {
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
                    mezclar_tramo(&mut salida[inicio..inicio + origen.len()], origen);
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
            if dibujo.is_some_and(|(capas, _)| std::ptr::eq(entrada, capas.activa()))
                && let Some(previa) = previa
            {
                for fila in 0..alto {
                    let inicio = (y + fila) * columnas + x;
                    componer(fila * ancho, &previa[inicio..inicio + ancho]);
                }
                continue;
            }
            let [dx, dy] = if let Some(movimiento) = &entrada.movimiento {
                let Some(delta) = movimiento.desplazamiento(indice) else {
                    continue;
                };
                delta
            } else {
                [0; 2]
            };
            if let Some(pose) = &entrada.deformacion {
                self.deformar_trasladada_en(
                    &entrada.pixeles,
                    pose,
                    [x as i32 - dx, y as i32 - dy],
                    [ancho, alto],
                    deformado,
                )?;
                componer(0, deformado);
                continue;
            }
            for ((bx, by), bloque) in entrada.pixeles.bloques() {
                let ox = bx as i32 * lado as i32;
                let oy = by as i32 * lado as i32;
                let izquierda = ox + dx;
                let arriba = oy + dy;
                let desde = (x as i32).max(izquierda);
                let hasta =
                    ((x + ancho) as i32).min(izquierda + (lado as i32).min(columnas as i32 - ox));
                if desde >= hasta {
                    continue;
                }
                let fin = ((y + alto) as i32).min(arriba + (lado as i32).min(filas as i32 - oy));
                for fila in (y as i32).max(arriba)..fin {
                    let inicio = (fila - arriba) as usize * lado + (desde - izquierda) as usize;
                    componer(
                        (fila as usize - y) * ancho + (desde as usize - x),
                        &bloque[inicio..inicio + (hasta - desde) as usize],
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
            capas.dimensiones(),
            Some((capas, previa)),
            &[],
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

fn validar_region(doc: &Documento, origen: [usize; 2], [w, h]: [usize; 2]) -> Result<usize, Error> {
    let d = doc.capas(doc.primero())?.dimensiones();
    if w == 0
        || h == 0
        || origen[0].saturating_add(w) > d.ancho_px() as usize
        || origen[1].saturating_add(h) > d.alto_px() as usize
    {
        return Err(Error::LongitudInvalida);
    }
    w.checked_mul(h).ok_or(Error::LongitudInvalida)
}

/// @brief Indica si componer estas pistas reservará búferes auxiliares (`frente`, recorte o pose).
fn requiere_auxiliares(pistas: &Pistas<'_>) -> bool {
    pistas
        .dibujos
        .iter()
        .zip(&pistas.enlazadas)
        .filter(|(local, extra)| local.is_some() || !extra.is_empty())
        .take(2)
        .count()
        > 1
        || pistas
            .enlazadas
            .iter()
            .flatten()
            .any(|c| c.deformacion.is_some())
        || pistas.dibujos.iter().flatten().any(|&(capas, _)| {
            capas
                .lista()
                .iter()
                .any(|c| c.visible && c.opacidad > 0 && (c.recortar || c.deformacion.is_some()))
        })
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
        let dimensiones = doc.capas(doc.primero())?.dimensiones();
        for (&dibujo, enlazadas) in pistas.dibujos.iter().zip(&pistas.enlazadas) {
            if dibujo.is_none() && enlazadas.is_empty() {
                continue;
            }
            if !tiene_salida {
                self.componer_fotograma_en(
                    dimensiones,
                    dibujo,
                    enlazadas,
                    indice,
                    origen,
                    tamano,
                    salida,
                    base_alfa,
                    deformado,
                )?;
                tiene_salida = true;
            } else {
                self.componer_fotograma_en(
                    dimensiones,
                    dibujo,
                    enlazadas,
                    indice,
                    origen,
                    tamano,
                    frente,
                    base_alfa,
                    deformado,
                )?;
                mezclar_tramo(salida, frente);
            }
        }
        if tiene_salida {
            return Ok(());
        }
        let total = validar_region(doc, origen, tamano)?;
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
        const FRANJA: usize = 32;
        let pistas = resolver_pistas(doc, tiempo, previa)?;
        let [ancho, alto] = tamano;
        let total = validar_region(doc, origen, tamano)?;
        let mut salida = Vec::new();
        let mut frente = Vec::new();
        let mut base_alfa = Vec::new();
        let mut deformado = Vec::new();
        if alto <= FRANJA || !requiere_auxiliares(&pistas) {
            self.componer_pistas_en(
                doc,
                tiempo,
                &pistas,
                origen,
                tamano,
                &mut salida,
                &mut frente,
                &mut base_alfa,
                &mut deformado,
            )?;
            return Ok(salida);
        }
        salida
            .try_reserve_exact(total)
            .map_err(|_| Error::SinMemoria)?;
        salida.resize(total, [0; 4]);
        let mut franja = Vec::new();
        for fila in (0..alto).step_by(FRANJA) {
            let filas = (alto - fila).min(FRANJA);
            self.componer_pistas_en(
                doc,
                tiempo,
                &pistas,
                [origen[0], origen[1] + fila],
                [ancho, filas],
                &mut franja,
                &mut frente,
                &mut base_alfa,
                &mut deformado,
            )?;
            salida[fila * ancho..(fila + filas) * ancho].copy_from_slice(&franja);
        }
        Ok(salida)
    }

    /// @brief Compone el instante y la piel de cebolla por franjas reutilizando búferes.
    /// @param tiempo Posición del cabezal desde cero.
    /// @return Región RGBA8 para presentar, sin alterar las capas.
    pub fn presentar_tiempo(
        &self,
        doc: &Documento,
        tiempo: usize,
        previa: Option<(IdFotograma, &[Pixel])>,
        origen: [usize; 2],
        tamano: [usize; 2],
        cebolla: Cebolla,
    ) -> Result<Vec<Pixel>, Error> {
        const FRANJA: usize = 32;
        let pistas_actuales = resolver_pistas(doc, tiempo, previa)?;
        let [ancho, alto] = tamano;
        let total = validar_region(doc, origen, tamano)?;
        let mut datos = Vec::new();
        let mut frente = Vec::new();
        let mut base_alfa = Vec::new();
        let mut deformado = Vec::new();
        let mut franja = Vec::new();
        if alto <= FRANJA || !requiere_auxiliares(&pistas_actuales) {
            self.componer_pistas_en(
                doc,
                tiempo,
                &pistas_actuales,
                origen,
                tamano,
                &mut datos,
                &mut frente,
                &mut base_alfa,
                &mut deformado,
            )?;
        } else {
            datos
                .try_reserve_exact(total)
                .map_err(|_| Error::SinMemoria)?;
            datos.resize(total, [0; 4]);
            for fila in (0..alto).step_by(FRANJA) {
                let filas = (alto - fila).min(FRANJA);
                self.componer_pistas_en(
                    doc,
                    tiempo,
                    &pistas_actuales,
                    [origen[0], origen[1] + fila],
                    [ancho, filas],
                    &mut franja,
                    &mut frente,
                    &mut base_alfa,
                    &mut deformado,
                )?;
                datos[fila * ancho..(fila + filas) * ancho].copy_from_slice(&franja);
            }
        }
        if cebolla == Cebolla::default() {
            return Ok(datos);
        }
        let fin = doc.duracion_reproduccion();
        // El primer fantasma aplicado queda más cerca del dibujo actual.
        for (cantidad, anteriores, tinte) in [
            (cebolla.anteriores, true, [78, 136, 240]),
            (cebolla.futuros, false, [255, 160, 80]),
        ] {
            for distancia in 1..=cantidad.min(4) {
                let vecino_t = if anteriores {
                    tiempo.checked_sub(usize::from(distancia))
                } else {
                    tiempo
                        .checked_add(usize::from(distancia))
                        .filter(|&t| t < fin)
                };
                let Some(vecino_t) = vecino_t else {
                    continue;
                };
                let pistas = resolver_pistas(doc, vecino_t, None)?;
                if pistas.dibujos.iter().all(Option::is_none)
                    && pistas.enlazadas.iter().all(Vec::is_empty)
                {
                    continue;
                }
                for fila in (0..alto).step_by(FRANJA) {
                    let filas = (alto - fila).min(FRANJA);
                    let destino = &mut datos[fila * ancho..(fila + filas) * ancho];
                    if destino.iter().all(|pixel| pixel[3] == 255) {
                        continue;
                    }
                    self.componer_pistas_en(
                        doc,
                        vecino_t,
                        &pistas,
                        [origen[0], origen[1] + fila],
                        [ancho, filas],
                        &mut franja,
                        &mut frente,
                        &mut base_alfa,
                        &mut deformado,
                    )?;
                    aplicar_silueta(destino, &franja, tinte, distancia)?;
                }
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
        if !capas.lista().iter().any(|c| {
            c.visible
                && c.opacidad > 0
                && c.activa_en_fotograma(tiempo)
                && c.pixeles.contar_bloques() > 0
        }) {
            return Ok(vec![[0; 4]; 32 * 20]);
        }
        let mut salida = Vec::with_capacity(32 * 20);
        let mut franja = Vec::new();
        let mut base_alfa = Vec::new();
        let mut deformado = Vec::new();
        for y in (0..alto).step_by(16) {
            self.componer_fotograma_en(
                capas.dimensiones(),
                Some((capas, None)),
                &[],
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

/// @brief Compone un píxel RGBA8 sobre otro con alfa recto.
#[must_use]
pub fn superponer_pixel(mut fondo: Pixel, frente: Pixel) -> Pixel {
    mezclar::<false>(&mut fondo, frente);
    fondo
}

/// @brief Superpone el dibujo actual a la silueta azul del fotograma anterior.
pub fn aplicar_cebolla(actual: &mut [Pixel], anterior: &[Pixel]) -> Result<(), Error> {
    aplicar_silueta(actual, anterior, [78, 136, 240], 1)
}

fn aplicar_silueta(
    actual: &mut [Pixel],
    anterior: &[Pixel],
    [r, g, b]: [u8; 3],
    distancia: u8,
) -> Result<(), Error> {
    if actual.len() != anterior.len() {
        return Err(Error::LongitudInvalida);
    }
    for (pixel, anterior) in actual.iter_mut().zip(anterior) {
        if anterior[3] < 3 || pixel[3] == 255 {
            continue;
        }
        let alfa = anterior[3] / (3 * distancia);
        if alfa > 0 {
            let mut fondo = [r, g, b, alfa];
            mezclar::<false>(&mut fondo, *pixel);
            *pixel = fondo;
        }
    }
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::{div255, div255_amplio, dividir, dividir_normal, mezclar, mezclar_tramo};

    #[test]
    fn comparar_tramos_y_colas_con_composicion_entera() {
        for largo in 0..=49 {
            for alfa in [0, 1, 127, 254, 255] {
                for variable in [false, true] {
                    let mut base = [[90, 48, 0, 119]; 49];
                    let mut frente = [[1, 209, 66, alfa]; 49];
                    for i in 16..32 {
                        base[i][1] = i as u8;
                        if variable {
                            frente[i][0] = i as u8;
                        }
                    }
                    let mut esperado = base;
                    for (f, &p) in esperado[..largo].iter_mut().zip(&frente) {
                        mezclar::<false>(f, p);
                    }
                    mezclar_tramo(&mut base[..largo], &frente[..largo]);
                    assert_eq!(base, esperado);
                }
            }
        }
    }

    #[test]
    fn conservar_color_para_todos_los_pares_de_alfa() {
        for alfa_base in 0..=255 {
            for alfa_frente in 0..=255 {
                let base = [17, 119, 238, alfa_base];
                let frente = [17, 119, 238, alfa_frente];
                let mut entero = base;
                let mut rapido = base;
                mezclar::<false>(&mut entero, frente);
                mezclar::<true>(&mut rapido, frente);
                assert_eq!(rapido, entero);
            }
        }
    }

    #[test]
    fn conservar_cocientes_a_ambos_lados_de_cada_entero() {
        for d in 1..=65_025 {
            let inverso = 1.0 / f64::from(d);
            for q in 0..=255 {
                let n: u32 = q * d;
                for candidato in [n.saturating_sub(1), n, n + 1] {
                    if candidato / d <= 255 {
                        assert_eq!(u32::from(dividir_normal(candidato, d)), candidato / d);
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
