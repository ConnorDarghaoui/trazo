//! @file warp.rs
//! @brief Muestreo puntual RGBA8 por coordenadas baricéntricas.

use trazo_core::{Capa, Deformacion, Error, LADO_BLOQUE_PX, Pixel};

use super::MotorCpu;

fn cruz([x, y]: [f32; 2], [u, v]: [f32; 2]) -> f32 {
    x * v - y * u
}
fn restar(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

impl MotorCpu {
    /// @brief Evalúa una región sobre una rejilla y un índice de bloques ya preparados.
    #[allow(clippy::too_many_arguments)]
    fn deformar_con_indice(
        &self,
        d: trazo_core::Dimensiones,
        nx: usize,
        ny: usize,
        p: &[[f32; 2]],
        indice: &[((u32, u32), &[Pixel])],
        [x, y]: [i32; 2],
        [ancho, alto]: [usize; 2],
        salida: &mut Vec<Pixel>,
    ) -> Result<(), Error> {
        let w = d.ancho_px() as usize;
        let h = d.alto_px() as usize;
        let total = ancho * alto;
        salida.clear();
        salida
            .try_reserve_exact(total)
            .map_err(|_| Error::SinMemoria)?;
        salida.resize(total, [0; 4]);
        if indice.is_empty() {
            return Ok(());
        }
        let dx = w as f32 / nx as f32;
        let dy = h as f32 / ny as f32;
        let max_x = d.ancho_px() - 1;
        let max_y = d.alto_px() - 1;
        // Un píxel de margen cubre el redondeo en las aristas compartidas.
        let bloques = |i: usize, paso: f32| {
            let inicio = (i as f32 * paso) as u32;
            let fin = ((i + 1) as f32 * paso) as u32;
            inicio.saturating_sub(1) / LADO_BLOQUE_PX..=(fin + 1) / LADO_BLOQUE_PX
        };
        let mut ultima_clave = (u32::MAX, u32::MAX);
        let mut ultimo_bloque: Option<&[Pixel]> = None;

        for j in 0..ny {
            for i in 0..nx {
                if !bloques(j, dy).any(|by| {
                    bloques(i, dx)
                        .any(|bx| indice.binary_search_by_key(&(bx, by), |&(k, _)| k).is_ok())
                }) {
                    continue;
                }
                let k = j * (nx + 1) + i;
                for (a, b, c, u, v, s) in [
                    (p[k], p[k + 1], p[k + nx + 1], i, j, 1.),
                    (p[k + nx + 2], p[k + nx + 1], p[k + 1], i + 1, j + 1, -1.),
                ] {
                    let rango = |e: usize, inicio: i32, ancho: usize| {
                        let min = a[e].min(b[e]).min(c[e]) as i32;
                        let max = a[e].max(b[e]).max(c[e]).ceil() as i32;
                        inicio.max(min)..(inicio + ancho as i32).min(max)
                    };
                    let filas = rango(1, y, alto);
                    let cols = rango(0, x, ancho);
                    if filas.is_empty() || cols.is_empty() {
                        continue;
                    }
                    let ab = restar(b, a);
                    let ac = restar(c, a);
                    let area = cruz(ab, ac);
                    if area == 0.0 {
                        continue;
                    }
                    let inv_area = 1.0 / area;
                    let dr_dx = ac[1] * inv_area;
                    let dt_dx = -ab[1] * inv_area;
                    let ds_dx = dr_dx + dt_dx;
                    let recortar = |mut lo: f32, mut hi: f32, val0: f32, slope: f32, lim: f32| {
                        // Resuelve val0 + slope * c >= lim en [lo, hi].
                        if slope > 0.0 {
                            lo = lo.max((lim - val0) / slope);
                        } else if slope < 0.0 {
                            hi = hi.min((lim - val0) / slope);
                        } else if val0 < lim {
                            return (1.0, 0.0);
                        }
                        (lo, hi)
                    };
                    // El mismo centro de píxel debe dar el mismo resultado en cualquier recorte.
                    for fila in filas {
                        let fila_base = (fila - y) as usize * ancho;
                        let py = fila as f32 + 0.5 - a[1];
                        let px0 = 0.5 - a[0];
                        let r0 = (px0 * ac[1] - py * ac[0]) * inv_area;
                        let t0 = (ab[0] * py - ab[1] * px0) * inv_area;
                        let mut lo = cols.start as f32;
                        let mut hi = (cols.end - 1) as f32;
                        (lo, hi) = recortar(lo, hi, r0, dr_dx, -1e-5);
                        (lo, hi) = recortar(lo, hi, t0, dt_dx, -1e-5);
                        (lo, hi) = recortar(lo, hi, -(r0 + t0), -ds_dx, -1.00001);
                        if lo > hi {
                            continue;
                        }
                        let c_ini = (lo.floor() as i32).max(cols.start);
                        let c_fin = ((hi.ceil() as i32) + 1).min(cols.end);
                        for col in c_ini..c_fin {
                            let ap = restar([col as f32 + 0.5, fila as f32 + 0.5], a);
                            let r = cruz(ap, ac) / area;
                            let t = cruz(ab, ap) / area;
                            if r < -1e-5 || t < -1e-5 || r + t > 1.00001 {
                                continue;
                            }
                            let sx = (((u as f32 + s * r) * dx) as u32).min(max_x);
                            let sy = (((v as f32 + s * t) * dy) as u32).min(max_y);
                            let clave = (sx / LADO_BLOQUE_PX, sy / LADO_BLOQUE_PX);
                            if clave != ultima_clave {
                                ultima_clave = clave;
                                ultimo_bloque = indice
                                    .binary_search_by_key(&clave, |&(cl, _)| cl)
                                    .ok()
                                    .map(|pos| indice[pos].1);
                            }
                            salida[fila_base + (col - x) as usize] =
                                if let Some(bloque) = ultimo_bloque {
                                    let local = ((sy % LADO_BLOQUE_PX) * LADO_BLOQUE_PX
                                        + (sx % LADO_BLOQUE_PX))
                                        as usize;
                                    bloque[local]
                                } else {
                                    [0; 4]
                                };
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// @brief Evalúa una región con centros de píxel a media unidad reutilizando `salida`.
    pub fn deformar_en(
        &self,
        capa: &Capa,
        pose: &Deformacion,
        [x, y]: [usize; 2],
        [ancho, alto]: [usize; 2],
        salida: &mut Vec<Pixel>,
    ) -> Result<(), Error> {
        let d = capa.dimensiones();
        let w = d.ancho_px() as usize;
        let h = d.alto_px() as usize;
        if d != pose.dimensiones()
            || ancho == 0
            || alto == 0
            || x.checked_add(ancho).is_none_or(|n| n > w)
            || y.checked_add(alto).is_none_or(|n| n > h)
        {
            return Err(Error::DimensionInvalida);
        }
        self.deformar_trasladada_en(capa, pose, [x as i32, y as i32], [ancho, alto], salida)
    }

    /// @brief Muestra una región en el espacio de la pose antes de trasladarla.
    /// @param origen Región de consulta con signo. El centro de píxel no cambia.
    pub(super) fn deformar_trasladada_en(
        &self,
        capa: &Capa,
        pose: &Deformacion,
        origen: [i32; 2],
        tamano: [usize; 2],
        salida: &mut Vec<Pixel>,
    ) -> Result<(), Error> {
        let d = capa.dimensiones();
        let [ancho, alto] = tamano;
        if capa.contar_bloques() == 0 {
            return self.deformar_con_indice(d, 1, 1, &[], &[], origen, [ancho, alto], salida);
        }
        let mut indice: Vec<((u32, u32), &[Pixel])> = Vec::new();
        indice
            .try_reserve_exact(capa.contar_bloques())
            .map_err(|_| Error::SinMemoria)?;
        indice.extend(capa.bloques());
        indice.sort_unstable_by_key(|&(clave, _)| clave);
        let (nx, ny, p) = pose.rejilla();
        self.deformar_con_indice(d, nx, ny, &p, &indice, origen, [ancho, alto], salida)
    }

    /// @brief Evalúa una región con centros de píxel a media unidad.
    pub fn deformar(
        &self,
        capa: &Capa,
        pose: &Deformacion,
        origen: [usize; 2],
        tamano: [usize; 2],
    ) -> Result<Vec<Pixel>, Error> {
        let mut salida = Vec::new();
        self.deformar_en(capa, pose, origen, tamano, &mut salida)?;
        Ok(salida)
    }

    /// @brief Fija la pose por franjas con un límite de bloques de salida.
    pub fn rasterizar(
        &self,
        capa: &Capa,
        pose: &Deformacion,
        max_bytes: usize,
    ) -> Result<Capa, Error> {
        let d = capa.dimensiones();
        if d != pose.dimensiones() {
            return Err(Error::DimensionInvalida);
        }
        let mut nueva = Capa::crear(d);
        if capa.contar_bloques() == 0 {
            return Ok(nueva);
        }
        let mut indice: Vec<((u32, u32), &[Pixel])> = Vec::new();
        indice
            .try_reserve_exact(capa.contar_bloques())
            .map_err(|_| Error::SinMemoria)?;
        indice.extend(capa.bloques());
        indice.sort_unstable_by_key(|&(clave, _)| clave);
        let (nx, ny, p) = pose.rejilla();
        let ancho = d.ancho_px() as usize;
        let alto = d.alto_px() as usize;
        let max_bloques = max_bytes / trazo_core::BYTES_BLOQUE;
        let mut franja = Vec::new();
        for y in (0..alto).step_by(64) {
            self.deformar_con_indice(
                d,
                nx,
                ny,
                &p,
                &indice,
                [0, y as i32],
                [ancho, 64.min(alto - y)],
                &mut franja,
            )?;
            for (i, &pixel) in franja.iter().enumerate() {
                if pixel[3] != 0 {
                    nueva.escribir_pixel((i % ancho) as u32, (y + i / ancho) as u32, pixel)?;
                    if nueva.contar_bloques() > max_bloques {
                        return Err(Error::PresupuestoInsuficiente);
                    }
                }
            }
        }
        Ok(nueva)
    }
}
