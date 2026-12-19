//! @file brush.rs
//! @brief Pincel circular duro con interpolación entera.

use super::{Dimensiones, Error};

/// @brief Radio máximo permitido del sello en píxeles.
pub const RADIO_MAXIMO_PX: u32 = 256;

const CANTIDAD_RADIOS: usize = RADIO_MAXIMO_PX as usize;
/// @brief Semianchos de discos enteros por radio y distancia vertical.
static SEMIANCHOS: [u8; CANTIDAD_RADIOS * (CANTIDAD_RADIOS + 1) / 2] = {
    let mut tabla = [0; CANTIDAD_RADIOS * (CANTIDAD_RADIOS + 1) / 2];
    let mut r = 0;
    while r < CANTIDAD_RADIOS {
        let base = r * (r + 1) / 2;
        let mut y = 0;
        while y <= r {
            tabla[base + y] = (r * r - y * y).isqrt() as u8;
            y += 1;
        }
        r += 1;
    }
    tabla
};

/// @brief Muestra puntual del sello; `radio_px == 0` interrumpe el contacto.
#[derive(Clone, Copy)]
pub struct Muestra {
    /// @brief Columna del lienzo en píxeles.
    pub x: u32,
    /// @brief Fila del lienzo en píxeles.
    pub y: u32,
    /// @brief Radio efectivo tras aplicar presión, en píxeles.
    pub radio_px: u32,
}

/// @brief Punta raster compacta. El alfa se comparte entre todos los sellos.
pub struct PuntaPincel {
    dimensiones: Dimensiones,
    alfa: Vec<u8>,
}

impl PuntaPincel {
    /// @brief Valida dimensiones, longitud y que exista tinta.
    pub fn crear(dimensiones: Dimensiones, alfa: Vec<u8>) -> Result<Self, Error> {
        if dimensiones.ancho_px().max(dimensiones.alto_px()) > RADIO_MAXIMO_PX
            || alfa.len() != (dimensiones.ancho_px() * dimensiones.alto_px()) as usize
            || alfa.iter().all(|&a| a == 0)
        {
            return Err(Error::DatosInvalidos);
        }
        Ok(Self { dimensiones, alfa })
    }

    /// @brief Repite la punta anclada a las coordenadas del documento.
    pub fn patron(&self, x: usize, y: usize) -> u8 {
        let ancho = self.dimensiones.ancho_px() as usize;
        let alto = self.dimensiones.alto_px() as usize;
        self.alfa[(y % alto) * ancho + x % ancho]
    }

    /// @brief Muestrea el centro del píxel con vecino más cercano y proporción constante.
    pub fn alfa(&self, sello: Muestra, x: usize, y: usize) -> u8 {
        let lado = 2 * i64::from(sello.radio_px) - 1;
        if lado < 1 {
            return 0;
        }
        let ancho = i64::from(self.dimensiones.ancho_px());
        let alto = i64::from(self.dimensiones.alto_px());
        let eje = ancho.max(alto);
        let escalar = |p: usize, centro, dimension| {
            let delta = i64::try_from(p).ok()?.checked_sub(i64::from(centro))?;
            if delta.abs_diff(0) > (lado / 2) as u64 {
                return None;
            }
            let numerador: i64 = 2 * delta * eje + lado * dimension;
            (0..2 * lado * dimension)
                .contains(&numerador)
                .then(|| (numerador / (2 * lado)) as usize)
        };
        match (escalar(x, sello.x, ancho), escalar(y, sello.y, alto)) {
            (Some(u), Some(v)) => self.alfa[v * ancho as usize + u],
            _ => 0,
        }
    }
}

/// @brief Estado incremental de un trazo en curso.
pub struct Trazo {
    dimensiones: Dimensiones,
    anterior: Option<Muestra>,
}

/// @brief Interpola linealmente dos enteros con redondeo al más cercano.
/// @param a Valor inicial.
/// @param b Valor final.
/// @param i Paso actual (`1..=n`).
/// @param n Total de pasos (`> 0`).
/// @return Valor interpolado.
fn interpolar(a: u32, b: u32, i: u32, n: u32) -> u32 {
    if i == n {
        b
    } else {
        (a * (n - i) + b * i + n / 2) / n
    }
}

impl Trazo {
    /// @brief Inicia un trazo vacío sin reservar píxeles.
    /// @param dimensiones Límites del lienzo en píxeles.
    /// @return Nuevo estado de trazo.
    pub fn crear(dimensiones: Dimensiones) -> Self {
        Self {
            dimensiones,
            anterior: None,
        }
    }

    /// @brief Interrumpe la continuidad para evitar unir segmentos separados.
    pub fn interrumpir(&mut self) {
        self.anterior = None;
    }

    /// @brief Interpola desde la muestra previa y emite tramos inclusivos por fila.
    /// @param muestra Centro y radio efectivo del sello.
    /// @param pintar Invocado como `(fila, x_inicio, x_fin)` dentro del lienzo.
    /// @return `Ok(())` o `Error::FueraDelLienzo` / `Error::RadioInvalido`.
    pub fn agregar(
        &mut self,
        muestra: Muestra,
        mut pintar: impl FnMut(usize, usize, usize),
    ) -> Result<(), Error> {
        self.agregar_tramos(muestra, false, |_, fila, a, b| pintar(fila, a, b))
    }

    /// @brief Emite cada tramo con la geometría del sello que lo produjo.
    pub fn agregar_tramos(
        &mut self,
        muestra: Muestra,
        cuadrado: bool,
        mut pintar: impl FnMut(Muestra, usize, usize, usize),
    ) -> Result<(), Error> {
        let ancho = self.dimensiones.ancho_px();
        let alto = self.dimensiones.alto_px();
        if muestra.x >= ancho || muestra.y >= alto {
            return Err(Error::FueraDelLienzo);
        }
        if muestra.radio_px > RADIO_MAXIMO_PX {
            return Err(Error::RadioInvalido);
        }
        if muestra.radio_px == 0 {
            self.interrumpir();
            return Ok(());
        }
        let inicio = self.anterior.replace(muestra).unwrap_or(muestra);
        let distancia = inicio
            .x
            .abs_diff(muestra.x)
            .max(inicio.y.abs_diff(muestra.y));
        let espaciado = (inicio.radio_px.min(muestra.radio_px) / 2).max(1);
        let pasos = distancia.div_ceil(espaciado).max(1);
        for i in 1..=pasos {
            let x = interpolar(inicio.x, muestra.x, i, pasos);
            let y = interpolar(inicio.y, muestra.y, i, pasos);
            let radio = interpolar(inicio.radio_px, muestra.radio_px, i, pasos) - 1;
            let base = (radio * (radio + 1) / 2) as usize;
            let semianchos = &SEMIANCHOS[base..=base + radio as usize];
            for fila in y.saturating_sub(radio)..=(y + radio).min(alto - 1) {
                let mitad = if cuadrado {
                    radio
                } else {
                    u32::from(semianchos[fila.abs_diff(y) as usize])
                };
                pintar(
                    Muestra {
                        x,
                        y,
                        radio_px: radio + 1,
                    },
                    fila as usize,
                    x.saturating_sub(mitad) as usize,
                    (x + mitad).min(ancho - 1) as usize,
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod pruebas {
    use super::{Dimensiones, Error, Muestra, Trazo};

    #[test]
    fn verificar_semianchos_y_recorte_para_todos_los_radios() -> Result<(), Error> {
        let d = Dimensiones::crear(600, 600)?;
        let mut trazo = Trazo::crear(d);
        for radio_px in 1..=super::RADIO_MAXIMO_PX {
            let r = radio_px as usize - 1;
            for (x, y) in [(300, 300), (1, 2), (599, 599)] {
                trazo.interrumpir();
                let mut esperada = (y as usize).saturating_sub(r);
                trazo.agregar(Muestra { x, y, radio_px }, |fila, a, b| {
                    let dy = fila.abs_diff(y as usize);
                    let ancho = (r * r - dy * dy).isqrt();
                    assert_eq!(fila, esperada);
                    assert_eq!(
                        (a, b),
                        (
                            (x as usize).saturating_sub(ancho),
                            (x as usize + ancho).min(599)
                        )
                    );
                    esperada += 1;
                })?;
                assert_eq!(esperada, (y as usize + r).min(599) + 1);
            }
        }
        Ok(())
    }

    #[test]
    fn unir_muestras_rapidas_y_recortar_sellos() -> Result<(), Error> {
        let mut trazo = Trazo::crear(Dimensiones::crear(300, 3)?);
        let mut mascara = std::collections::BTreeSet::new();
        for x in [299, 0] {
            trazo.agregar(
                Muestra {
                    x,
                    y: 1,
                    radio_px: 1,
                },
                |y, a, b| {
                    for i in a..=b {
                        mascara.insert((i, y));
                    }
                },
            )?;
        }
        assert_eq!(mascara.len(), 300);
        assert!(mascara.iter().all(|(_, y)| *y == 1));
        trazo.interrumpir();
        let mut filas = 0;
        trazo.agregar(
            Muestra {
                x: 0,
                y: 0,
                radio_px: 256,
            },
            |_, a, b| {
                assert_eq!(a, 0);
                assert!(b <= 255);
                filas += 1;
            },
        )?;
        assert_eq!(filas, 3);
        Ok(())
    }

    #[test]
    fn cortar_al_perder_presion() -> Result<(), Error> {
        let mut trazo = Trazo::crear(Dimensiones::crear(20, 1)?);
        let mut puntos = Vec::new();
        for (x, radio_px) in [(0, 1), (1, 0), (19, 1)] {
            trazo.agregar(Muestra { x, y: 0, radio_px }, |_, a, b| {
                puntos.extend(a..=b)
            })?;
        }
        assert_eq!(puntos, [0, 19]);
        assert_eq!(
            trazo.agregar(
                Muestra {
                    x: 20,
                    y: 0,
                    radio_px: 1
                },
                |_, _, _| {}
            ),
            Err(Error::FueraDelLienzo)
        );
        Ok(())
    }
}
