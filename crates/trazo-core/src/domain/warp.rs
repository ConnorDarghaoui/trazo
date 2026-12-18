//! @file warp.rs
//! @brief Pose relativa a una referencia regular inmutable.

use std::sync::Arc;

use super::{Dimensiones, Error};

/// @brief Topología y método de interpolación de desplazamientos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TipoDeformacion {
    /// @brief De una a doce celdas por eje.
    Malla {
        columnas: u8,
        filas: u8,
        bicubica: bool,
    },
    /// @brief Tres controles con influencia radial en píxeles.
    Curva { radio: u16 },
}

/// @brief Desplazamientos enteros en píxeles, por filas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deformacion {
    dimensiones: Dimensiones,
    tipo: TipoDeformacion,
    cambios: Arc<[[i16; 2]]>,
}

impl TipoDeformacion {
    /// @brief Valida la topología antes de reservar sus controles.
    pub fn cantidad(self) -> Result<usize, Error> {
        match self {
            Self::Malla {
                columnas, filas, ..
            } if (1..=12).contains(&columnas) && (1..=12).contains(&filas) => {
                Ok(usize::from(columnas + 1) * usize::from(filas + 1))
            }
            Self::Curva { radio: 10..=500 } => Ok(3),
            _ => Err(Error::DatosInvalidos),
        }
    }
}

const SUBPASOS: usize = 6;
const MAX_CTRL: usize = 13;
const MAX_REJ: usize = 12 * SUBPASOS + 1;

/// @brief Pesos de la base Catmull-Rom en los 6 subpasos exactos `k / 6`.
const PESOS_CUBICOS: [[f32; 4]; SUBPASOS] = {
    let mut tabla = [[0.0f32; 4]; SUBPASOS];
    let mut k = 0;
    while k < SUBPASOS {
        let t = k as f32 / SUBPASOS as f32;
        let t2 = t * t;
        let t3 = t2 * t;
        tabla[k] = [
            0.5 * (-t + 2.0 * t2 - t3),
            1.0 + 0.5 * (-5.0 * t2 + 3.0 * t3),
            0.5 * (t + 4.0 * t2 - 3.0 * t3),
            0.5 * (-t2 + t3),
        ];
        k += 1;
    }
    tabla
};

/// @brief Pesos bilineales en los 6 subpasos exactos `k / 6`.
const PESOS_LINEALES: [[f32; 2]; SUBPASOS] = {
    let mut tabla = [[0.0f32; 2]; SUBPASOS];
    let mut k = 0;
    while k < SUBPASOS {
        let t = k as f32 / SUBPASOS as f32;
        tabla[k] = [1.0 - t, t];
        k += 1;
    }
    tabla
};

fn interpolar(t: f32, ultimo: usize, cubica: bool, valor: impl Fn(usize) -> f32) -> f32 {
    let i = (t.floor() as usize).min(ultimo - 1);
    let t = t - i as f32;
    let b = valor(i);
    let c = valor(i + 1);
    if !cubica {
        return b + (c - b) * t;
    }
    let a = valor(i.saturating_sub(1));
    let d = valor((i + 2).min(ultimo));
    b + 0.5 * t * (c - a + t * (2. * a - 5. * b + 4. * c - d + t * (3. * (b - c) + d - a)))
}

impl Deformacion {
    /// @brief Crea la pose neutra.
    pub fn crear(d: Dimensiones, tipo: TipoDeformacion) -> Result<Self, Error> {
        Ok(Self {
            dimensiones: d,
            tipo,
            cambios: vec![[0; 2]; tipo.cantidad()?].into(),
        })
    }
    /// @brief Dimensiones de referencia.
    pub fn dimensiones(&self) -> Dimensiones {
        self.dimensiones
    }
    /// @brief Topología de referencia.
    pub fn tipo(&self) -> TipoDeformacion {
        self.tipo
    }
    /// @brief Controles relativos, en píxeles.
    pub fn cambios(&self) -> &[[i16; 2]] {
        &self.cambios
    }
    /// @brief Posición de cada control sobre el lienzo.
    pub fn nodos(&self) -> impl Iterator<Item = [f32; 2]> + '_ {
        self.cambios.iter().enumerate().map(|(i, &[x, y])| {
            let (u, v) = match self.tipo {
                TipoDeformacion::Malla {
                    columnas, filas, ..
                } => {
                    let paso = usize::from(columnas) + 1;
                    (
                        (i % paso) as f32 / f32::from(columnas),
                        (i / paso) as f32 / f32::from(filas),
                    )
                }
                TipoDeformacion::Curva { .. } => ((i + 1) as f32 / 4., 0.5),
            };
            [
                u * self.dimensiones.ancho_px() as f32 + f32::from(x),
                v * self.dimensiones.alto_px() as f32 + f32::from(y),
            ]
        })
    }
    /// @brief Devuelve columnas, filas y vértices destino por filas. UV implícitas.
    pub fn rejilla(&self) -> (usize, usize, Vec<[f32; 2]>) {
        let w = self.dimensiones.ancho_px() as f32;
        let h = self.dimensiones.alto_px() as f32;
        if let TipoDeformacion::Malla {
            columnas,
            filas,
            bicubica,
        } = self.tipo
        {
            let c = usize::from(columnas);
            let f = usize::from(filas);
            let nx = c * SUBPASOS;
            let ny = f * SUBPASOS;
            let ancho_rej = nx + 1;
            let paso_x = w / nx as f32;
            let paso_y = h / ny as f32;
            // Producto tensorial separable en pila (0 heap auxiliar) con pesos precalculados.
            let mut horiz = [[0.0f32; 2]; MAX_CTRL * MAX_REJ];
            for cy in 0..=f {
                let fila_ctrl = &self.cambios[cy * (c + 1)..(cy + 1) * (c + 1)];
                let fila_h = &mut horiz[cy * ancho_rej..(cy + 1) * ancho_rej];
                for (i, dst) in fila_h.iter_mut().enumerate() {
                    let cx = (i / SUBPASOS).min(c - 1);
                    let sub = i - cx * SUBPASOS;
                    if sub == 0 {
                        *dst = [f32::from(fila_ctrl[cx][0]), f32::from(fila_ctrl[cx][1])];
                    } else if sub == SUBPASOS {
                        *dst = [
                            f32::from(fila_ctrl[cx + 1][0]),
                            f32::from(fila_ctrl[cx + 1][1]),
                        ];
                    } else if !bicubica {
                        let [w0, w1] = PESOS_LINEALES[sub];
                        let a = fila_ctrl[cx];
                        let b = fila_ctrl[cx + 1];
                        *dst = [
                            w0 * f32::from(a[0]) + w1 * f32::from(b[0]),
                            w0 * f32::from(a[1]) + w1 * f32::from(b[1]),
                        ];
                    } else {
                        let [w0, w1, w2, w3] = PESOS_CUBICOS[sub];
                        let p0 = fila_ctrl[cx.saturating_sub(1)];
                        let p1 = fila_ctrl[cx];
                        let p2 = fila_ctrl[cx + 1];
                        let p3 = fila_ctrl[(cx + 2).min(c)];
                        *dst = [
                            w0 * f32::from(p0[0])
                                + w1 * f32::from(p1[0])
                                + w2 * f32::from(p2[0])
                                + w3 * f32::from(p3[0]),
                            w0 * f32::from(p0[1])
                                + w1 * f32::from(p1[1])
                                + w2 * f32::from(p2[1])
                                + w3 * f32::from(p3[1]),
                        ];
                    }
                }
            }
            let mut puntos = Vec::with_capacity(ancho_rej * (ny + 1));
            for j in 0..=ny {
                let py = j as f32 * paso_y;
                let cy = (j / SUBPASOS).min(f - 1);
                let sub = j - cy * SUBPASOS;
                if sub == 0 {
                    let base = cy * ancho_rej;
                    for i in 0..=nx {
                        let [dx, dy] = horiz[base + i];
                        puntos.push([i as f32 * paso_x + dx, py + dy]);
                    }
                } else if sub == SUBPASOS {
                    let base = (cy + 1) * ancho_rej;
                    for i in 0..=nx {
                        let [dx, dy] = horiz[base + i];
                        puntos.push([i as f32 * paso_x + dx, py + dy]);
                    }
                } else if !bicubica {
                    let [w0, w1] = PESOS_LINEALES[sub];
                    let b0 = cy * ancho_rej;
                    let b1 = (cy + 1) * ancho_rej;
                    for i in 0..=nx {
                        let a = horiz[b0 + i];
                        let b = horiz[b1 + i];
                        puntos.push([
                            i as f32 * paso_x + w0 * a[0] + w1 * b[0],
                            py + w0 * a[1] + w1 * b[1],
                        ]);
                    }
                } else {
                    let [w0, w1, w2, w3] = PESOS_CUBICOS[sub];
                    let b0 = cy.saturating_sub(1) * ancho_rej;
                    let b1 = cy * ancho_rej;
                    let b2 = (cy + 1) * ancho_rej;
                    let b3 = (cy + 2).min(f) * ancho_rej;
                    for i in 0..=nx {
                        let p0 = horiz[b0 + i];
                        let p1 = horiz[b1 + i];
                        let p2 = horiz[b2 + i];
                        let p3 = horiz[b3 + i];
                        puntos.push([
                            i as f32 * paso_x + w0 * p0[0] + w1 * p1[0] + w2 * p2[0] + w3 * p3[0],
                            py + w0 * p0[1] + w1 * p1[1] + w2 * p2[1] + w3 * p3[1],
                        ]);
                    }
                }
            }
            return (nx, ny, puntos);
        }
        let (nx, ny) = (64, 48);
        let TipoDeformacion::Curva { radio } = self.tipo else {
            return (0, 0, Vec::new());
        };
        let radio_f = f32::from(radio);
        let radio2 = radio_f * radio_f;
        let inv_radio = 1.0 / radio_f;
        // Precalcula la curva 1D una sola vez para las 65 columnas en vez de 49 veces por columna.
        let mut curva_x = [[0.0f32; 2]; 65];
        let mut dx_seg = [0.0f32; 65];
        let mut px_col = [0.0f32; 65];
        for i in 0..=nx {
            let u = i as f32 / nx as f32;
            let s = u.clamp(0.25, 0.75);
            px_col[i] = u * w;
            dx_seg[i] = (u - s) * w;
            curva_x[i] = [
                interpolar(4. * s - 1., 2, true, |k| f32::from(self.cambios[k][0])),
                interpolar(4. * s - 1., 2, true, |k| f32::from(self.cambios[k][1])),
            ];
        }
        let mut puntos = Vec::with_capacity((nx + 1) * (ny + 1));
        for j in 0..=ny {
            let v = j as f32 / ny as f32;
            let py = v * h;
            let dy_base = (v - 0.5) * h;
            let dy2 = dy_base * dy_base;
            if dy2 >= radio2 {
                for &px in &px_col {
                    puntos.push([px, py]);
                }
                continue;
            }
            for i in 0..=nx {
                let d2 = dx_seg[i] * dx_seg[i] + dy2;
                if d2 >= radio2 {
                    puntos.push([px_col[i], py]);
                } else {
                    let t = 1.0 - d2.sqrt() * inv_radio;
                    let peso = t * t * (3.0 - 2.0 * t);
                    puntos.push([px_col[i] + peso * curva_x[i][0], py + peso * curva_x[i][1]]);
                }
            }
        }
        (nx, ny, puntos)
    }
    /// @brief Rechaza triángulos colapsados o invertidos.
    pub fn reconstruir(
        d: Dimensiones,
        tipo: TipoDeformacion,
        cambios: Vec<[i16; 2]>,
    ) -> Result<Self, Error> {
        if cambios.len() != tipo.cantidad()? {
            return Err(Error::DatosInvalidos);
        }
        let pose = Self {
            dimensiones: d,
            tipo,
            cambios: cambios.into(),
        };
        let (nx, ny, p) = pose.rejilla();
        for y in 0..ny {
            for x in 0..nx {
                let i = y * (nx + 1) + x;
                let a = p[i + 1];
                let b = p[i + nx + 1];
                let lado =
                    |c: [f32; 2]| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
                if lado(p[i]) <= 0. || lado(p[i + nx + 2]) >= 0. {
                    return Err(Error::DatosInvalidos);
                }
            }
        }
        Ok(pose)
    }
    /// @brief Mueve una selección sin alterar la pose inicial.
    pub fn mover(&self, indices: &[usize], delta: [i16; 2]) -> Result<Self, Error> {
        let mut cambios = self.cambios.to_vec();
        for (k, &i) in indices.iter().enumerate() {
            if indices[..k].contains(&i) {
                return Err(Error::DatosInvalidos);
            }
            let p = cambios.get_mut(i).ok_or(Error::DatosInvalidos)?;
            for eje in 0..2 {
                p[eje] = p[eje]
                    .checked_add(delta[eje])
                    .ok_or(Error::DatosInvalidos)?;
            }
        }
        Self::reconstruir(self.dimensiones, self.tipo, cambios)
    }
}
