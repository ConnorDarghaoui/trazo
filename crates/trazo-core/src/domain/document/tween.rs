//! @file tween.rs
//! @brief Intermedios reversibles sin copiar los píxeles de referencia.

use super::{Documento, Error, Fotograma, IdFotograma, MAX_FOTOGRAMAS, Marca};
use crate::{Deformacion, EntradaCapa, IdCapa, TipoDeformacion};

/// @brief Curva temporal entre dos poses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Interpolacion {
    /// @brief Velocidad constante.
    #[default]
    Lineal,
    /// @brief Tangentes nulas en ambos extremos.
    Suave,
    /// @brief Entrada cuadrática.
    Acelerar,
    /// @brief Salida cuadrática.
    Frenar,
    /// @brief Ordenadas de control cúbicas en porcentaje, abscisas 1/3 y 2/3.
    Bezier(u8, u8),
    /// @brief Catmull-Rom con los extremos repetidos.
    CatmullRom,
    /// @brief Giro rígido global con velocidad constante.
    Giro,
}

/// @brief Camino espacial seguido por los nodos entre poses clave.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Trayectoria {
    /// @brief Desplazamiento recto entre extremos.
    #[default]
    Lineal,
    /// @brief Arco circular del centro geométrico, con ángulo firmado en grados.
    Circular(i16),
    /// @brief Vuelta completa alrededor de un centro a un radio firmado del origen.
    Vuelta(i16),
    /// @brief Rotación rígida global por Procrustes 2D más deformación residual.
    Giro,
    /// @brief Spline Catmull-Rom centrípeto (alfa = 0.5) usando poses vecinas.
    CatmullRom,
}

struct Cambio {
    indice: usize,
    capa: usize,
    antes: Option<Deformacion>,
    despues: Deformacion,
}

pub(crate) struct Lote {
    pub(crate) inicio: IdFotograma,
    insercion: Option<(usize, usize)>,
    cambios: Vec<Cambio>,
    bytes: usize,
}

/// @brief Calcula el centroide geométrico de los nodos de una pose.
/// @param pose Pose de referencia.
/// @return Coordenadas `[x, y]` del centroide.
fn centroide(pose: &Deformacion) -> [f64; 2] {
    let n = pose.cambios().len() as f64;
    let [sx, sy] = pose.nodos().fold([0., 0.], |[x, y], [u, v]| {
        [x + f64::from(u), y + f64::from(v)]
    });
    [sx / n, sy / n]
}

/// @brief Interpola un escalar linealmente entre `a` y `b`.
fn mezclar(a: f64, b: f64, s: f64) -> f64 {
    a + (b - a) * s
}

/// @brief Corrección sobre el centroide lineal para recorrer un arco de cuerda fija.
fn correccion_circular(a: [f64; 2], b: [f64; 2], s: f64, grados: i16) -> [f64; 2] {
    if grados == 0 {
        return [0.; 2];
    }
    let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
    let theta = f64::from(grados).to_radians();
    let cot = (theta * 0.5).tan().recip();
    let [rx, ry] = [0.5 * (-dx + dy * cot), 0.5 * (-dy - dx * cot)];
    let (seno, coseno) = (s * theta).sin_cos();
    [
        (coseno - 1.) * rx - seno * ry - dx * s,
        seno * rx + (coseno - 1.) * ry - dy * s,
    ]
}

/// @brief Interpola un punto 2D mediante spline Catmull-Rom centrípeto (Barry-Goldman, alfa = 0.5).
/// @param p0 Punto anterior (o reflejado).
/// @param p1 Extremo inicial del tramo.
/// @param p2 Extremo final del tramo.
/// @param p3 Punto posterior (o reflejado).
/// @param s Progreso normalizado en `[0, 1]`.
/// @return Punto interpolado `[x, y]`.
fn catmull_rom_centripeto(
    p0: [f64; 2],
    p1: [f64; 2],
    p2: [f64; 2],
    p3: [f64; 2],
    s: f64,
) -> [f64; 2] {
    let dist_raiz = |a: [f64; 2], b: [f64; 2]| {
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        dx.mul_add(dx, dy * dy).sqrt().sqrt()
    };
    let d12 = dist_raiz(p1, p2);
    if d12 <= 1e-6 {
        return p1;
    }
    let d01 = dist_raiz(p0, p1);
    let d23 = dist_raiz(p2, p3);
    let t0 = 0.0;
    let t1 = t0 + if d01 > 1e-6 { d01 } else { d12 };
    let t2 = t1 + d12;
    let t3 = t2 + if d23 > 1e-6 { d23 } else { d12 };
    let u = t1 + s * (t2 - t1);

    let combinar = |ta: f64, tb: f64, a: [f64; 2], b: [f64; 2]| -> [f64; 2] {
        let w0 = (tb - u) / (tb - ta);
        let w1 = (u - ta) / (tb - ta);
        [w0 * a[0] + w1 * b[0], w0 * a[1] + w1 * b[1]]
    };

    let a1 = combinar(t0, t1, p0, p1);
    let a2 = combinar(t1, t2, p1, p2);
    let a3 = combinar(t2, t3, p2, p3);
    let b1 = combinar(t0, t2, a1, a2);
    let b2 = combinar(t1, t3, a2, a3);
    combinar(t1, t2, b1, b2)
}

impl Interpolacion {
    /// @brief Devuelve la trayectoria espacial asociada por defecto a esta variante.
    #[must_use]
    pub fn trayectoria_por_defecto(self) -> Trayectoria {
        match self {
            Self::Giro => Trayectoria::Giro,
            Self::CatmullRom => Trayectoria::CatmullRom,
            _ => Trayectoria::Lineal,
        }
    }

    /// @brief Evalúa el progreso normalizado en [0, 1].
    pub fn evaluar(self, t: f64) -> Result<f64, Error> {
        if !(0.0..=1.0).contains(&t) {
            return Err(Error::DatosInvalidos);
        }
        Ok(match self {
            Self::Lineal | Self::Giro => t,
            Self::Suave => t * t * (3. - 2. * t),
            Self::Acelerar => t * t,
            Self::Frenar => t * (2. - t),
            Self::Bezier(a, b) if a <= 100 && b <= 100 => {
                let u = 1. - t;
                t * t * t + 3. * u * t * (u * f64::from(a) + t * f64::from(b)) / 100.
            }
            Self::Bezier(..) => return Err(Error::DatosInvalidos),
            Self::CatmullRom => t * (0.5 + t * (1.5 - t)),
        })
    }

    /// @brief Evalúa desde los originales y redondea una sola vez a píxeles.
    pub fn pose(self, a: &Deformacion, b: &Deformacion, t: f64) -> Result<Deformacion, Error> {
        self.pose_con_trayectoria(a, b, t, self.trayectoria_por_defecto(), None, None)
    }

    /// @brief Evalúa combinando curva temporal y trayectoria espacial con vecinos opcionales.
    /// @param a Pose inicial del tramo.
    /// @param b Pose final del tramo.
    /// @param t Progreso normalizado en `[0, 1]`.
    /// @param trayectoria Camino espacial (recta, arco circular, giro o spline centrípeto).
    /// @param anterior Pose compatible anterior a `a` para continuidad `C1` en `CatmullRom`.
    /// @param posterior Pose compatible posterior a `b` para continuidad `C1` en `CatmullRom`.
    /// @return Pose interpolada validada o `Error`.
    pub fn pose_con_trayectoria(
        self,
        a: &Deformacion,
        b: &Deformacion,
        t: f64,
        trayectoria: Trayectoria,
        anterior: Option<&Deformacion>,
        posterior: Option<&Deformacion>,
    ) -> Result<Deformacion, Error> {
        let s = self.evaluar(t)?;
        if a.tipo() != b.tipo() || a.dimensiones() != b.dimensiones() {
            return Err(Error::PosesIncompatibles);
        }
        if matches!(trayectoria, Trayectoria::Circular(grados) if !(-270..=270).contains(&grados)) {
            return Err(Error::DatosInvalidos);
        }
        if matches!(trayectoria, Trayectoria::Vuelta(radio) if radio == 0 || radio.unsigned_abs() > 4096 || a != b)
        {
            return Err(Error::DatosInvalidos);
        }
        if s == 0. || s == 1. {
            return Ok(if s == 0. { a } else { b }.clone());
        }
        let n = a.cambios().len();
        let mut valores = Vec::with_capacity(n);
        match trayectoria {
            Trayectoria::Lineal | Trayectoria::Circular(_) | Trayectoria::Vuelta(_) => {
                let correccion = match trayectoria {
                    Trayectoria::Circular(grados) => {
                        correccion_circular(centroide(a), centroide(b), s, grados)
                    }
                    Trayectoria::Vuelta(radio) => {
                        let (seno, coseno) = (s * std::f64::consts::TAU).sin_cos();
                        [
                            f64::from(radio.unsigned_abs()) * (1. - coseno),
                            f64::from(radio) * seno,
                        ]
                    }
                    _ => [0.; 2],
                };
                for (p, q) in a.cambios().iter().zip(b.cambios()) {
                    let [x, y] = std::array::from_fn(|i| {
                        mezclar(f64::from(p[i]), f64::from(q[i]), s) + correccion[i]
                    });
                    valores.push([
                        i16::try_from(x.round() as i64).map_err(|_| Error::DatosInvalidos)?,
                        i16::try_from(y.round() as i64).map_err(|_| Error::DatosInvalidos)?,
                    ]);
                }
            }
            Trayectoria::Giro => {
                // Descomposición rígida global (Procrustes / Kabsch 2D):
                // 1 ángulo coherente para toda la pose, más interpolación residual en el marco rotado.
                let [cx_a, cy_a] = centroide(a);
                let [cx_b, cy_b] = centroide(b);
                let (mut cruz, mut punto) = (0.0f64, 0.0f64);
                for (p, q) in a.nodos().zip(b.nodos()) {
                    let (ax, ay) = (f64::from(p[0]) - cx_a, f64::from(p[1]) - cy_a);
                    let (bx, by) = (f64::from(q[0]) - cx_b, f64::from(q[1]) - cy_b);
                    cruz += ax * by - ay * bx;
                    punto += ax * bx + ay * by;
                }
                let theta = if cruz.hypot(punto) > 1e-9 {
                    cruz.atan2(punto)
                } else {
                    0.0
                };
                let (sin_a, cos_a) = (s * theta).sin_cos();
                let (sin_b, cos_b) = (-(1.0 - s) * theta).sin_cos();
                let cx = mezclar(cx_a, cx_b, s);
                let cy = mezclar(cy_a, cy_b, s);
                for ((p, q), d) in a.nodos().zip(b.nodos()).zip(a.cambios()) {
                    let (ax, ay) = (f64::from(p[0]) - cx_a, f64::from(p[1]) - cy_a);
                    let (bx, by) = (f64::from(q[0]) - cx_b, f64::from(q[1]) - cy_b);
                    let (rax, ray) = (cos_a * ax - sin_a * ay, sin_a * ax + cos_a * ay);
                    let (rbx, rby) = (cos_b * bx - sin_b * by, sin_b * bx + cos_b * by);
                    let rx = mezclar(rax, rbx, s);
                    let ry = mezclar(ray, rby, s);
                    let dx = cx + rx - f64::from(p[0]) + f64::from(d[0]);
                    let dy = cy + ry - f64::from(p[1]) + f64::from(d[1]);
                    valores.push([
                        i16::try_from(dx.round() as i64).map_err(|_| Error::DatosInvalidos)?,
                        i16::try_from(dy.round() as i64).map_err(|_| Error::DatosInvalidos)?,
                    ]);
                }
            }
            Trayectoria::CatmullRom => {
                let p_ant =
                    anterior.filter(|p| p.tipo() == a.tipo() && p.dimensiones() == a.dimensiones());
                let p_pos = posterior
                    .filter(|p| p.tipo() == a.tipo() && p.dimensiones() == a.dimensiones());
                for i in 0..n {
                    let p1 = [f64::from(a.cambios()[i][0]), f64::from(a.cambios()[i][1])];
                    let p2 = [f64::from(b.cambios()[i][0]), f64::from(b.cambios()[i][1])];
                    let p0 = match p_ant {
                        Some(p) => [f64::from(p.cambios()[i][0]), f64::from(p.cambios()[i][1])],
                        None => [2.0 * p1[0] - p2[0], 2.0 * p1[1] - p2[1]],
                    };
                    let p3 = match p_pos {
                        Some(p) => [f64::from(p.cambios()[i][0]), f64::from(p.cambios()[i][1])],
                        None => [2.0 * p2[0] - p1[0], 2.0 * p2[1] - p1[1]],
                    };
                    let [dx, dy] = catmull_rom_centripeto(p0, p1, p2, p3, s);
                    valores.push([
                        i16::try_from(dx.round() as i64).map_err(|_| Error::DatosInvalidos)?,
                        i16::try_from(dy.round() as i64).map_err(|_| Error::DatosInvalidos)?,
                    ]);
                }
            }
        }
        Deformacion::reconstruir(a.dimensiones(), a.tipo(), valores)
            .map_err(|_| Error::PosesIncompatibles)
    }
}

impl Documento {
    /// @brief Busca poses compatibles inmediatamente anterior y posterior al tramo `[inicio, fin]`.
    /// @param inicio Fotograma inicial del tramo (en orden temporal).
    /// @param fin Fotograma final del tramo (en orden temporal).
    /// @param id_capa Identificador de la capa objetivo.
    /// @param tipo Topología requerida para compatibilidad.
    /// @return Par `(anterior, posterior)` con las poses vecinas compatibles si existen.
    pub fn poses_vecinas(
        &self,
        inicio: IdFotograma,
        fin: IdFotograma,
        id_capa: IdCapa,
        tipo: TipoDeformacion,
    ) -> (Option<&Deformacion>, Option<&Deformacion>) {
        if self.capas(inicio).is_err() || self.capas(fin).is_err() {
            return (None, None);
        }
        let pista = self.marcas[inicio.0].pista;
        if self.marcas[fin.0].pista != pista {
            return (None, None);
        }
        let Some(pos_inicio) = self.orden.iter().position(|&i| i == inicio.0) else {
            return (None, None);
        };
        let Some(pos_fin) = self.orden.iter().position(|&i| i == fin.0) else {
            return (None, None);
        };
        if pos_inicio >= pos_fin {
            return (None, None);
        }
        let buscar_pose = |indice: usize| -> Option<&Deformacion> {
            let entrada = self
                .canal
                .fotogramas
                .get(indice)?
                .base
                .lista()
                .iter()
                .find(|c| c.id == id_capa && c.visible)?;
            entrada.deformacion.as_ref().filter(|p| p.tipo() == tipo)
        };
        let anterior = self.orden[..pos_inicio]
            .iter()
            .rev()
            .copied()
            .find(|&i| self.marcas[i].pista == pista)
            .and_then(buscar_pose);
        let posterior = self.orden[pos_fin + 1..]
            .iter()
            .copied()
            .find(|&i| self.marcas[i].pista == pista)
            .and_then(buscar_pose);
        (anterior, posterior)
    }
}

impl Lote {
    pub(crate) fn memoria_bytes(&self) -> usize {
        self.bytes
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn preparar(
        doc: &Documento,
        origen: IdFotograma,
        destino: IdFotograma,
        cantidad: usize,
        curva: Interpolacion,
        trayectoria: Trayectoria,
        confirmar: bool,
        limite: usize,
    ) -> Result<Self, Error> {
        let id = doc.capas(origen)?.activa().id;
        doc.capas(destino)?;
        let pista = doc.marcas[origen.0].pista;
        if origen == destino || !doc.visible(pista) || doc.marcas[destino.0].pista != pista {
            return Err(Error::PosesIncompatibles);
        }
        let pos_origen = doc.posicion(origen)?;
        let pos_destino = doc.posicion(destino)?;
        let (inicio, fin, pos_inicio, pos_fin) = if pos_origen < pos_destino {
            (origen, destino, pos_origen, pos_destino)
        } else {
            (destino, origen, pos_destino, pos_origen)
        };
        let sitio = doc
            .orden
            .iter()
            .position(|&i| i == inicio.0)
            .ok_or(Error::FotogramaInexistente)?
            + 1;
        let intermedios = || {
            doc.orden[sitio..]
                .iter()
                .copied()
                .take_while(|&i| i != fin.0)
                .filter(|&i| doc.marcas[i].pista == pista)
        };
        let existentes = intermedios().count();
        let insertar = existentes == 0;
        let n = if insertar { cantidad } else { existentes };
        if n == 0
            || n > MAX_FOTOGRAMAS
            || insertar
                && (n > 1000
                    || n + doc.contar_fotogramas() > MAX_FOTOGRAMAS
                    || n + doc.duracion(pista) > MAX_FOTOGRAMAS)
        {
            return Err(Error::PresupuestoInsuficiente);
        }
        let capa = |i: usize| {
            doc.canal.fotogramas[i]
                .base
                .lista()
                .iter()
                .enumerate()
                .find(|(_, c)| c.id == id && c.visible && !c.bloqueada && c.movimiento.is_none())
                .ok_or(Error::PosesIncompatibles)
        };
        let extremo = |i| {
            capa(i)?
                .1
                .deformacion
                .as_ref()
                .ok_or(Error::PosesIncompatibles)
        };
        let a = extremo(inicio.0)?;
        let b = extremo(fin.0)?;
        if a.tipo() != b.tipo() || a.dimensiones() != b.dimensiones() {
            return Err(Error::PosesIncompatibles);
        }
        let (anterior, posterior) = if trayectoria == Trayectoria::CatmullRom {
            doc.poses_vecinas(inicio, fin, id, a.tipo())
        } else {
            (None, None)
        };
        let base = doc.capas(inicio)?;
        let extra = if insertar {
            size_of::<Fotograma>()
                + size_of::<Marca>()
                + size_of::<usize>()
                + base
                    .lista()
                    .iter()
                    .map(|c| size_of::<EntradaCapa>() + c.pixeles.contar_bloques() * 32)
                    .sum::<usize>()
        } else {
            size_of_val(a.cambios())
        };
        let bytes =
            size_of::<Self>() + n * (size_of::<Cambio>() + size_of_val(a.cambios()) + extra);
        if bytes > limite {
            return Err(Error::PresupuestoInsuficiente);
        }
        let insercion = if insertar {
            doc.secuencia.checked_add(n).ok_or(Error::SinMemoria)?;
            Some((sitio, doc.secuencia + 1))
        } else {
            None
        };
        let mut cambios = Vec::new();
        cambios
            .try_reserve_exact(n)
            .map_err(|_| Error::SinMemoria)?;
        let mut progresos = doc.progresos_intermedios(pista, pos_inicio, pos_fin, n);
        for i in intermedios().chain(std::iter::repeat(inicio.0)).take(n) {
            let (columna, entrada) = capa(i)?;
            let antes = if insertar {
                None
            } else {
                entrada.deformacion.clone()
            };
            if let Some(p) = &antes {
                if p.tipo() != a.tipo() {
                    return Err(Error::PosesIncompatibles);
                }
                if !confirmar {
                    return Err(Error::ConfirmacionNecesaria);
                }
            }
            let t = progresos.next().ok_or(Error::PosesIncompatibles)?;
            let despues = curva.pose_con_trayectoria(a, b, t, trayectoria, anterior, posterior)?;
            cambios.push(Cambio {
                indice: i,
                capa: columna,
                antes,
                despues,
            });
        }
        Ok(Self {
            inicio,
            insercion,
            cambios,
            bytes,
        })
    }

    pub(crate) fn aplicar(&self, doc: &mut Documento, avanzar: bool) -> Result<(), Error> {
        let n = self.cambios.len();
        let fotos = &mut doc.canal.fotogramas;
        if let Some((sitio, serie)) = self.insercion {
            if !avanzar {
                doc.orden.drain(sitio..sitio + n);
                fotos.truncate(fotos.len() - n);
                doc.marcas.truncate(doc.marcas.len() - n);
                return Ok(());
            }
            fotos.try_reserve(n).map_err(|_| Error::SinMemoria)?;
            doc.marcas.try_reserve(n).map_err(|_| Error::SinMemoria)?;
            doc.orden.try_reserve(n).map_err(|_| Error::SinMemoria)?;
            let pista = doc.marcas[self.inicio.0].pista;
            let unir = doc.orden[sitio..]
                .iter()
                .map(|&i| doc.marcas[i])
                .find(|m| m.pista == pista)
                .is_some_and(|m| m.unir);
            for (k, c) in self.cambios.iter().enumerate() {
                let mut base = fotos[c.indice].base.clone();
                for capa in &mut base.lista {
                    capa.movimiento = None;
                }
                base.lista[c.capa].deformacion = Some(c.despues.clone());
                doc.orden.push(fotos.len());
                fotos.push(Fotograma {
                    serie: serie + k,
                    base,
                });
                doc.marcas.push(Marca {
                    pista,
                    unir,
                    ..Marca::default()
                });
            }
            doc.orden[sitio..].rotate_right(n);
            doc.secuencia = doc.secuencia.max(serie + n - 1);
        } else {
            for c in &self.cambios {
                fotos[c.indice].base.lista[c.capa].deformacion = if avanzar {
                    Some(c.despues.clone())
                } else {
                    c.antes.clone()
                };
            }
        }
        Ok(())
    }
}
