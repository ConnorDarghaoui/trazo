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
            let nx = c * 6;
            let ny = f * 6;
            let ancho_rej = nx + 1;
            // Producto tensorial separable: interpolar primero en X (f+1 filas), luego en Y.
            let mut horiz = vec![[0.0f32; 2]; (f + 1) * ancho_rej];
            for cy in 0..=f {
                let fila_ctrl = &self.cambios[cy * (c + 1)..(cy + 1) * (c + 1)];
                let fila_h = &mut horiz[cy * ancho_rej..(cy + 1) * ancho_rej];
                for (i, dst) in fila_h.iter_mut().enumerate() {
                    let tx = (i as f32 / nx as f32) * c as f32;
                    for (eje, val) in dst.iter_mut().enumerate() {
                        *val = interpolar(tx, c, bicubica, |x| f32::from(fila_ctrl[x][eje]));
                    }
                }
            }
            let mut puntos = Vec::with_capacity(ancho_rej * (ny + 1));
            for j in 0..=ny {
                let v = j as f32 / ny as f32;
                let ty = v * f as f32;
                let py = v * h;
                for i in 0..=nx {
                    let u = i as f32 / nx as f32;
                    let dx = interpolar(ty, f, bicubica, |cy| horiz[cy * ancho_rej + i][0]);
                    let dy = interpolar(ty, f, bicubica, |cy| horiz[cy * ancho_rej + i][1]);
                    puntos.push([u * w + dx, py + dy]);
                }
            }
            return (nx, ny, puntos);
        }
        let (nx, ny) = (64, 48);
        let TipoDeformacion::Curva { radio } = self.tipo else {
            return (0, 0, Vec::new());
        };
        let mut puntos = Vec::with_capacity((nx + 1) * (ny + 1));
        for j in 0..=ny {
            let v = j as f32 / ny as f32;
            let py = v * h;
            let dy_base = (v - 0.5) * h;
            for i in 0..=nx {
                let u = i as f32 / nx as f32;
                let s = u.clamp(0.25, 0.75);
                let distancia = ((u - s) * w).hypot(dy_base);
                let t = (1. - distancia / f32::from(radio)).max(0.);
                let peso = t * t * (3. - 2. * t);
                let dx = peso * interpolar(4. * s - 1., 2, true, |k| f32::from(self.cambios[k][0]));
                let dy = peso * interpolar(4. * s - 1., 2, true, |k| f32::from(self.cambios[k][1]));
                puntos.push([u * w + dx, py + dy]);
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
