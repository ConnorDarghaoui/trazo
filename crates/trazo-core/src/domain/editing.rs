//! @file editing.rs
//! @brief Máscaras binarias, recortes, transformaciones y reglas.

use super::{Dimensiones, Error, Pixel};

/// @brief Coordenadas de píxel `(x, y)` desde la esquina superior izquierda.
pub type Punto = (u32, u32);

/// @brief Máscara binaria con caja envolvente inclusiva; reserva bits solo en formas irregulares.
pub struct Mascara {
    dimensiones: Dimensiones,
    bits: Vec<u64>,
    minimo: Punto,
    maximo: Punto,
}

/// @brief Recorte RGBA8 acompañado de su máscara local para conservar huecos.
pub struct Recorte {
    lienzo: Dimensiones,
    origen: Punto,
    mascara: Mascara,
    pixeles: Vec<Pixel>,
}

/// @brief Convierte una coordenada de lienzo en índice lineal de búfer.
/// @param d Dimensiones del lienzo.
/// @param p Coordenada `(x, y)` válida dentro de `d`.
/// @return Índice lineal `y * ancho + x`.
fn indice(d: Dimensiones, (x, y): Punto) -> usize {
    (y * d.ancho_px() + x) as usize
}

impl Mascara {
    /// @brief Reserva una máscara vacía con un bit por píxel.
    /// @param d Dimensiones del lienzo.
    /// @return Máscara vacía o `Error::SinMemoria`.
    fn vacia(d: Dimensiones) -> Result<Self, Error> {
        let n = (d.ancho_px() * d.alto_px()).div_ceil(64) as usize;
        let mut bits = Vec::new();
        bits.try_reserve_exact(n).map_err(|_| Error::SinMemoria)?;
        bits.resize(n, 0);
        Ok(Self {
            dimensiones: d,
            bits,
            minimo: (d.ancho_px(), d.alto_px()),
            maximo: (0, 0),
        })
    }

    /// @brief Marca un píxel y expande la caja envolvente.
    /// @param p Coordenada válida dentro del lienzo.
    fn marcar(&mut self, p: Punto) {
        let i = indice(self.dimensiones, p);
        self.bits[i / 64] |= 1 << (i % 64);
        self.minimo = (self.minimo.0.min(p.0), self.minimo.1.min(p.1));
        self.maximo = (self.maximo.0.max(p.0), self.maximo.1.max(p.1));
    }

    /// @brief Marca un tramo horizontal inclusivo `[x0, x1]` en palabras de 64 bits.
    /// @param y Fila válida dentro del lienzo.
    /// @param x0 Columna inicial inclusiva (`<= x1`).
    /// @param x1 Columna final inclusiva (`< ancho`).
    fn marcar_tramo(&mut self, y: u32, x0: u32, x1: u32) {
        let base = (y * self.dimensiones.ancho_px()) as usize;
        let i0 = base + x0 as usize;
        let i1 = base + x1 as usize;
        let w0 = i0 / 64;
        let b0 = i0 % 64;
        let w1 = i1 / 64;
        let b1 = i1 % 64;
        if w0 == w1 {
            self.bits[w0] |= (!0u64 << b0) & (!0u64 >> (63 - b1));
        } else {
            self.bits[w0] |= !0u64 << b0;
            self.bits[w0 + 1..w1].fill(!0u64);
            self.bits[w1] |= !0u64 >> (63 - b1);
        }
        self.minimo = (self.minimo.0.min(x0), self.minimo.1.min(y));
        self.maximo = (self.maximo.0.max(x1), self.maximo.1.max(y));
    }

    /// @brief Comprueba si un píxel pertenece a la máscara sin materializar colores.
    /// @param p Coordenada a consultar.
    /// @return `true` si el píxel está seleccionado.
    pub fn contiene(&self, p: Punto) -> bool {
        if self.bits.is_empty() {
            return (self.minimo.0..=self.maximo.0).contains(&p.0)
                && (self.minimo.1..=self.maximo.1).contains(&p.1);
        }
        if p.0 >= self.dimensiones.ancho_px() || p.1 >= self.dimensiones.alto_px() {
            return false;
        }
        let i = indice(self.dimensiones, p);
        self.bits[i / 64] & (1 << (i % 64)) != 0
    }

    /// @brief Devuelve la memoria reservada por el mapa de bits, sin metadatos.
    /// @return Capacidad reservada en bytes.
    pub fn memoria_bytes(&self) -> usize {
        self.bits.capacity() * 8
    }

    /// @brief Recorre los píxeles seleccionados en orden de lectura.
    /// @return Iterador de coordenadas `(x, y)`.
    pub fn puntos(&self) -> impl Iterator<Item = Punto> + '_ {
        (self.minimo.1..=self.maximo.1)
            .flat_map(move |y| (self.minimo.0..=self.maximo.0).map(move |x| (x, y)))
            .filter(|&p| self.contiene(p))
    }

    /// @brief Construye una máscara rectangular (2 puntos) o de lazo par-impar (3..=4096).
    /// @param d Dimensiones del lienzo.
    /// @param puntos Vértices en coordenadas del documento.
    /// @return Máscara resultante o `Error::DatosInvalidos` / `Error::SinMemoria`.
    pub fn seleccionar(d: Dimensiones, puntos: &[Punto]) -> Result<Self, Error> {
        if !(2..=4096).contains(&puntos.len())
            || puntos
                .iter()
                .any(|&(x, y)| x >= d.ancho_px() || y >= d.alto_px())
        {
            return Err(Error::DatosInvalidos);
        }
        if let &[a, b] = puntos {
            return Ok(Self {
                dimensiones: d,
                bits: Vec::new(),
                minimo: (a.0.min(b.0), a.1.min(b.1)),
                maximo: (a.0.max(b.0), a.1.max(b.1)),
            });
        }
        let mut mascara = Self::vacia(d)?;
        let mut cortes = Vec::new();
        cortes
            .try_reserve_exact(puntos.len())
            .map_err(|_| Error::SinMemoria)?;
        let mut min_y = d.alto_px();
        let mut max_y = 0;
        for &(_, py) in puntos {
            min_y = min_y.min(py);
            max_y = max_y.max(py);
        }
        for y in min_y..=max_y {
            cortes.clear();
            let mut a = puntos[0];
            for &b in puntos[1..].iter().chain(&puntos[..1]) {
                if (a.1 > y) != (b.1 > y) {
                    let t =
                        (f64::from(y) + 0.5 - f64::from(a.1)) / (f64::from(b.1) - f64::from(a.1));
                    let x = f64::from(a.0) + t * (f64::from(b.0) - f64::from(a.0));
                    cortes.push((x - 0.5).ceil().clamp(0., f64::from(d.ancho_px())) as u32);
                }
                a = b;
            }
            cortes.sort_unstable();
            for par in cortes.as_chunks::<2>().0 {
                if par[0] < par[1] {
                    mascara.marcar_tramo(y, par[0], par[1] - 1);
                }
            }
        }
        if mascara.minimo.0 > mascara.maximo.0 {
            return Err(Error::DatosInvalidos);
        }
        Ok(mascara)
    }

    /// @brief Selecciona la región 4-conexa con igualdad RGBA exacta desde `inicio`.
    /// @param d Dimensiones del lienzo.
    /// @param pixeles Búfer RGBA8 completo del lienzo.
    /// @param inicio Semilla dentro del lienzo y de `limite` si existe.
    /// @param limite Máscara opcional que acota la expansión.
    /// @return Máscara de la región o `Error::DatosInvalidos` / `Error::SinMemoria`.
    pub fn region(
        d: Dimensiones,
        pixeles: &[Pixel],
        inicio: Punto,
        limite: Option<&Self>,
    ) -> Result<Self, Error> {
        let ancho = d.ancho_px();
        let alto = d.alto_px();
        if inicio.0 >= ancho
            || inicio.1 >= alto
            || pixeles.len() != (ancho * alto) as usize
            || limite.is_some_and(|m| m.dimensiones != d || !m.contiene(inicio))
        {
            return Err(Error::DatosInvalidos);
        }
        let color = pixeles[indice(d, inicio)];
        if limite.is_none_or(|m| m.bits.is_empty()) {
            let (min, max) =
                limite.map_or(((0, 0), (ancho - 1, alto - 1)), |m| (m.minimo, m.maximo));
            let fila = |y| &pixeles[indice(d, (min.0, y))..=indice(d, (max.0, y))];
            let semilla = fila(inicio.1);
            let (izquierda, derecha) = semilla.split_at((inicio.0 - min.0) as usize);
            if derecha.iter().all(|&p| p == color)
                && izquierda.iter().rev().all(|&p| p == color)
                && (min.1..inicio.1).rev().all(|y| fila(y) == semilla)
                && (inicio.1 + 1..=max.1).all(|y| fila(y) == semilla)
            {
                return Self::seleccionar(d, &[min, max]);
            }
        }
        let mut mascara = Self::vacia(d)?;
        let mut pila = Vec::new();
        pila.try_reserve(1).map_err(|_| Error::SinMemoria)?;
        pila.push(inicio);
        let ancho_us = ancho as usize;
        let bits = &mut mascara.bits;
        while let Some((sx, y)) = pila.pop() {
            let base = y as usize * ancho_us;
            let fila = &pixeles[base..base + ancho_us];
            let sx_us = sx as usize;
            let idx_s = base + sx_us;
            if (bits[idx_s / 64] & (1 << (idx_s % 64))) != 0 || fila[sx_us] != color {
                continue;
            }
            if limite.is_some_and(|lim| !lim.contiene((sx, y))) {
                continue;
            }
            let mut x0 = sx_us;
            while x0 > 0 {
                let nx = x0 - 1;
                let idx = base + nx;
                if (bits[idx / 64] & (1 << (idx % 64))) != 0
                    || fila[nx] != color
                    || limite.is_some_and(|lim| !lim.contiene((nx as u32, y)))
                {
                    break;
                }
                x0 = nx;
            }
            let mut x1 = sx_us;
            while x1 + 1 < ancho_us {
                let nx = x1 + 1;
                let idx = base + nx;
                if (bits[idx / 64] & (1 << (idx % 64))) != 0
                    || fila[nx] != color
                    || limite.is_some_and(|lim| !lim.contiene((nx as u32, y)))
                {
                    break;
                }
                x1 = nx;
            }
            // Marcar tramo [x0, x1] por palabras de 64 bits.
            let i0 = base + x0;
            let i1 = base + x1;
            let w0 = i0 / 64;
            let b0 = i0 % 64;
            let w1 = i1 / 64;
            let b1 = i1 % 64;
            if w0 == w1 {
                bits[w0] |= (!0u64 << b0) & (!0u64 >> (63 - b1));
            } else {
                bits[w0] |= !0u64 << b0;
                bits[w0 + 1..w1].fill(!0u64);
                bits[w1] |= !0u64 >> (63 - b1);
            }
            mascara.minimo = (mascara.minimo.0.min(x0 as u32), mascara.minimo.1.min(y));
            mascara.maximo = (mascara.maximo.0.max(x1 as u32), mascara.maximo.1.max(y));
            for ny in [y.checked_sub(1), (y + 1 < alto).then_some(y + 1)]
                .into_iter()
                .flatten()
            {
                let nbase = ny as usize * ancho_us;
                let nfila = &pixeles[nbase..nbase + ancho_us];
                let mut en_tramo = false;
                let mut x = x0;
                while x <= x1 {
                    let idx = nbase + x;
                    let w = idx / 64;
                    let b = idx % 64;
                    if b == 0 && bits[w] == !0u64 {
                        en_tramo = false;
                        x += 64;
                        continue;
                    }
                    let libre = (bits[w] & (1 << b)) == 0
                        && nfila[x] == color
                        && limite.is_none_or(|lim| lim.contiene((x as u32, ny)));
                    if libre {
                        if !en_tramo {
                            pila.try_reserve(1).map_err(|_| Error::SinMemoria)?;
                            pila.push((x as u32, ny));
                            en_tramo = true;
                        }
                    } else {
                        en_tramo = false;
                    }
                    x += 1;
                }
            }
        }
        Ok(mascara)
    }

    /// @brief Copia el rectángulo envolvente de `pixeles` conservando la máscara local.
    /// @param pixeles Búfer RGBA8 completo del lienzo.
    /// @return `Recorte` listo para pegar o transformar, o error de longitud/memoria.
    pub fn copiar(&self, pixeles: &[Pixel]) -> Result<Recorte, Error> {
        let d = self.dimensiones;
        if pixeles.len() != (d.ancho_px() * d.alto_px()) as usize {
            return Err(Error::LongitudInvalida);
        }
        let (x, y) = self.minimo;
        let ancho = self.maximo.0 - x + 1;
        let mut datos = Vec::new();
        datos
            .try_reserve_exact((ancho * (self.maximo.1 - y + 1)) as usize)
            .map_err(|_| Error::SinMemoria)?;
        for fila in y..=self.maximo.1 {
            let i = indice(d, (x, fila));
            datos.extend_from_slice(&pixeles[i..i + ancho as usize]);
        }
        let alto = self.maximo.1 - y + 1;
        let tamano = Dimensiones::crear(ancho, alto)?;
        let mascara = if self.bits.is_empty() {
            Self::seleccionar(tamano, &[(0, 0), (ancho - 1, alto - 1)])?
        } else {
            let mut local = Self::vacia(tamano)?;
            for (u, v) in self.puntos() {
                local.marcar((u - x, v - y));
            }
            local
        };
        Ok(Recorte {
            origen: (x, y),
            lienzo: d,
            mascara,
            pixeles: datos,
        })
    }
}

impl Recorte {
    /// @brief Devuelve la capacidad reservada en bytes por píxeles y máscara.
    /// @return Memoria reservada en bytes.
    pub fn memoria_bytes(&self) -> usize {
        self.pixeles.capacity() * 4 + self.mascara.memoria_bytes()
    }

    /// @brief Evalúa el recorte por muestreo inverso de vecino más cercano.
    /// @param centro Centro opcional en píxeles de destino; `None` conserva el original.
    /// @param escala Factor de escala en `[0.01, 16.0]`.
    /// @param angulo_grados Ángulo finito de giro en grados.
    /// @return Iterador de `(x, y, Pixel)` recortado al lienzo o `Error::DatosInvalidos`.
    pub fn transformar(
        &self,
        centro: Option<Punto>,
        escala: f64,
        angulo_grados: f64,
    ) -> Result<impl Iterator<Item = (u32, u32, Pixel)> + '_, Error> {
        let m = &self.mascara;
        let d = self.lienzo;
        if !(0.01..=16.).contains(&escala)
            || !angulo_grados.is_finite()
            || centro.is_some_and(|(x, y)| x >= d.ancho_px() || y >= d.alto_px())
        {
            return Err(Error::DatosInvalidos);
        }
        let (sx, sy) = (
            f64::from(m.minimo.0 + m.maximo.0) / 2.,
            f64::from(m.minimo.1 + m.maximo.1) / 2.,
        );
        let (cx, cy) = centro.map_or(
            (sx + f64::from(self.origen.0), sy + f64::from(self.origen.1)),
            |(x, y)| (f64::from(x) + sx.fract(), f64::from(y) + sy.fract()),
        );
        let (s, c) = match angulo_grados.rem_euclid(360.) {
            0. => (0., 1.),
            90. => (1., 0.),
            180. => (0., -1.),
            270. => (-1., 0.),
            _ => angulo_grados.to_radians().sin_cos(),
        };
        let ancho = m.dimensiones.ancho_px();
        let alto = m.dimensiones.alto_px();
        let limites = |centro: f64, radio: f64, tope: u32| {
            ((centro - radio).floor().max(0.) as u32)
                ..(((centro + radio).ceil() + 1.).min(f64::from(tope)) as u32)
        };
        let rx = escala * (c.abs() * f64::from(ancho) + s.abs() * f64::from(alto)) / 2.;
        let ry = escala * (s.abs() * f64::from(ancho) + c.abs() * f64::from(alto)) / 2.;
        let columnas = limites(cx, rx, d.ancho_px());
        Ok(limites(cy, ry, d.alto_px()).flat_map(move |y| {
            let v = (f64::from(y) - cy) / escala;
            columnas.clone().filter_map(move |x| {
                let u = (f64::from(x) - cx) / escala;
                let a = (sx + c * u + s * v + 0.5).floor();
                let b = (sy - s * u + c * v + 0.5).floor();
                if a < 0. || b < 0. || a >= f64::from(ancho) || b >= f64::from(alto) {
                    return None;
                }
                let p = (a as u32, b as u32);
                if !m.contiene(p) {
                    return None;
                }
                let i = p.1 * ancho + p.0;
                Some((x, y, self.pixeles[i as usize]))
            })
        }))
    }
}

/// @brief Guías geométricas definidas por un arrastre de referencia.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Regla {
    /// @brief Rectas concurrentes en el punto de fuga.
    Perspectiva(Punto),
    /// @brief Circunferencias concéntricas alrededor del centro.
    Circular(Punto),
    /// @brief Rectas paralelas al vector definido por ambos puntos.
    Paralela(Punto, Punto),
}

impl Regla {
    /// @brief Proyecta un punto sobre la trayectoria fijada al iniciar el trazo.
    /// @param inicio Primer punto del trazo.
    /// @param p Punto actual del puntero.
    /// @param d Dimensiones del lienzo para recorte.
    /// @return Punto proyectado dentro del lienzo o `None` si queda fuera o degenerado.
    pub fn proyectar(self, inicio: Punto, p: Punto, d: Dimensiones) -> Option<Punto> {
        let xy = |(x, y): Punto| (f64::from(x), f64::from(y));
        let (x, y) = xy(p);
        let (a, b) = xy(inicio);
        let (u, v) = match self {
            Self::Circular(centro) => {
                let (cx, cy) = xy(centro);
                let radio = (a - cx).hypot(b - cy);
                let distancia = (x - cx).hypot(y - cy);
                if distancia == 0. {
                    return None;
                }
                (
                    cx + (x - cx) * radio / distancia,
                    cy + (y - cy) * radio / distancia,
                )
            }
            _ => {
                let (origen, fin) = match self {
                    Self::Paralela(i, f) => (i, f),
                    Self::Perspectiva(i) => (i, inicio),
                    Self::Circular(_) => return None,
                };
                let (ix, iy) = xy(origen);
                let (fx, fy) = xy(fin);
                let (dx, dy) = (fx - ix, fy - iy);
                let norma = dx * dx + dy * dy;
                if norma == 0. {
                    return None;
                }
                let t = ((x - a) * dx + (y - b) * dy) / norma;
                (a + t * dx, b + t * dy)
            }
        };
        let (u, v) = (u.round(), v.round());
        (u >= 0. && v >= 0. && u < f64::from(d.ancho_px()) && v < f64::from(d.alto_px()))
            .then_some((u as u32, v as u32))
    }
}
