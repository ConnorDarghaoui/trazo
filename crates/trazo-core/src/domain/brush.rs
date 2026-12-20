//! @file brush.rs
//! @brief Pincel circular duro con interpolación entera.

use super::{Capa, Dimensiones, Error, Pixel};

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
#[derive(Clone, Copy, PartialEq, Eq)]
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
    sellada: Option<Muestra>,
    restante_px: u32,
    espaciado_pct: u8,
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

impl Capa {
    /// @brief Difumina un píxel hacia el promedio premultiplicado de sus vecinos 3 × 3.
    /// @param intensidad Mezcla con el promedio en [0, 255].
    /// @return Píxel RGBA8 o error cuando el centro queda fuera del lienzo.
    pub fn difuminar_pixel(&self, x: u32, y: u32, intensidad: u8) -> Result<Pixel, Error> {
        let centro = self.leer_pixel(x, y)?;
        if intensidad == 0 {
            return Ok(centro);
        }
        let original = centro.map(u32::from);
        let dimensiones = self.dimensiones();
        let mut suma = [0; 4];
        let mut cantidad = 0;
        for fila in y.saturating_sub(1)..=(y + 1).min(dimensiones.alto_px() - 1) {
            for columna in x.saturating_sub(1)..=(x + 1).min(dimensiones.ancho_px() - 1) {
                let [r, g, b, a] = self.leer_pixel(columna, fila)?.map(u32::from);
                suma[0] += r * a;
                suma[1] += g * a;
                suma[2] += b * a;
                suma[3] += a;
                cantidad += 1;
            }
        }
        let peso_vecinos = u32::from(intensidad);
        let peso_original = cantidad * (255 - peso_vecinos);
        let alfa = original[3] * peso_original + suma[3] * peso_vecinos;
        let divisor = cantidad * 255;
        let salida_alfa = (alfa + divisor / 2) / divisor;
        if salida_alfa == 0 {
            return Ok([0; 4]);
        }
        let canal = |i: usize| {
            ((original[i] * original[3] * peso_original + suma[i] * peso_vecinos + alfa / 2) / alfa)
                as u8
        };
        Ok([canal(0), canal(1), canal(2), salida_alfa as u8])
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
            sellada: None,
            restante_px: 1,
            espaciado_pct: 25,
        }
    }

    /// @brief Interrumpe la continuidad para evitar unir segmentos separados.
    pub fn interrumpir(&mut self) {
        self.anterior = None;
        self.sellada = None;
    }

    /// @brief Configura la distancia entre sellos como porcentaje del diámetro.
    pub fn con_espaciado(mut self, porcentaje: u8) -> Self {
        self.espaciado_pct = porcentaje.clamp(1, 100);
        self
    }

    fn paso(&self, radio_px: u32) -> u32 {
        (2 * radio_px * u32::from(self.espaciado_pct) / 100).max(1)
    }

    fn emitir(
        &mut self,
        sello: Muestra,
        cuadrado: bool,
        pintar: &mut impl FnMut(Muestra, usize, usize, usize),
    ) {
        if self.sellada == Some(sello) {
            return;
        }
        self.sellada = Some(sello);
        let Muestra { x, y, radio_px } = sello;
        let radio = radio_px - 1;
        let base = (radio * (radio + 1) / 2) as usize;
        let semianchos = &SEMIANCHOS[base..=base + radio as usize];
        for fila in y.saturating_sub(radio)..=(y + radio).min(self.dimensiones.alto_px() - 1) {
            let mitad = if cuadrado {
                radio
            } else {
                u32::from(semianchos[fila.abs_diff(y) as usize])
            };
            pintar(
                sello,
                fila as usize,
                x.saturating_sub(mitad) as usize,
                (x + mitad).min(self.dimensiones.ancho_px() - 1) as usize,
            );
        }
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
        self.agregar_tramos(muestra, false, false, |_, fila, a, b| pintar(fila, a, b))
    }

    /// @brief Emite cada tramo con la geometría del sello que lo produjo.
    pub fn agregar_tramos(
        &mut self,
        muestra: Muestra,
        cuadrado: bool,
        terminar: bool,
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
        let Some(inicio) = self.anterior.replace(muestra) else {
            self.emitir(muestra, cuadrado, &mut pintar);
            self.restante_px = self.paso(muestra.radio_px);
            return Ok(());
        };
        let distancia = inicio
            .x
            .abs_diff(muestra.x)
            .max(inicio.y.abs_diff(muestra.y));
        let mut posicion = self
            .restante_px
            .min(self.paso(inicio.radio_px.min(muestra.radio_px)));
        while posicion <= distancia {
            let sello = Muestra {
                x: interpolar(inicio.x, muestra.x, posicion, distancia),
                y: interpolar(inicio.y, muestra.y, posicion, distancia),
                radio_px: interpolar(inicio.radio_px, muestra.radio_px, posicion, distancia),
            };
            self.emitir(sello, cuadrado, &mut pintar);
            posicion += self.paso(sello.radio_px);
        }
        self.restante_px = posicion - distancia;
        if terminar || distancia == 0 && inicio.radio_px != muestra.radio_px {
            self.emitir(muestra, cuadrado, &mut pintar);
            self.restante_px = self.paso(muestra.radio_px);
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
    fn conservar_espaciado_y_extremos_con_muestreo_irregular() -> Result<(), Error> {
        let d = Dimensiones::crear(300, 160)?;
        let sellos = |xs: &[u32]| -> Result<Vec<(u32, u32)>, Error> {
            let mut t = Trazo::crear(d).con_espaciado(25);
            let mut resultado = Vec::new();
            for (i, &x) in xs.iter().enumerate() {
                let muestra = Muestra {
                    x,
                    y: x / 2,
                    radio_px: 16,
                };
                t.agregar_tramos(muestra, false, i + 1 == xs.len(), |s, fila, _, _| {
                    if fila == s.y as usize {
                        resultado.push((s.x, s.y));
                    }
                })?;
            }
            Ok(resultado)
        };
        let esperado: Vec<_> = (0..=200)
            .step_by(8)
            .chain([202])
            .map(|x| (x, x / 2))
            .collect();
        assert_eq!(sellos(&[0, 202])?, esperado);
        assert_eq!(sellos(&[0, 2, 6, 32, 138, 166, 202])?, esperado);
        Ok(())
    }

    #[test]
    fn difuminar_borde_en_alfa_premultiplicado() -> Result<(), Error> {
        let mut capa = super::Capa::crear(Dimensiones::crear(2, 2)?);
        capa.escribir_pixel(0, 0, [240, 20, 10, 255])?;
        assert_eq!(capa.difuminar_pixel(0, 0, 0)?, [240, 20, 10, 255]);
        assert_eq!(capa.difuminar_pixel(0, 0, 255)?, [240, 20, 10, 64]);
        assert_eq!(capa.difuminar_pixel(1, 0, 255)?, [240, 20, 10, 64]);
        assert!(capa.difuminar_pixel(2, 0, 255).is_err());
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
