//! @file document.rs
//! @brief Documento, canal y gestión de fotogramas.

mod tween;
pub(super) use tween::Lote;
pub use tween::{Interpolacion, Trayectoria};

use super::{Capa, Capas, Dimensiones, Error, IdCapa};

/// @brief Límite de la secuencia editable.
pub const MAX_FOTOGRAMAS: usize = 1440;
/// @brief Frecuencia de proyectos anteriores al formato 4.
pub const FPS_INICIALES: u32 = 24;

/// @brief Máximo de canales simultáneos.
pub const MAX_PISTAS: u8 = 8;

/// @brief Ubicación y organización temporal de un dibujo.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Marca {
    /// @brief Canal desde cero, en orden de fondo a frente.
    pub pista: u8,
    /// @brief Tiempos vacíos tras el dibujo.
    pub espacio: u16,
    /// @brief Pertenece al mismo grupo que el dibujo anterior.
    pub unir: bool,
    /// @brief Visibilidad del canal, solo en su primera marca.
    pub oculta: bool,
}

/// @brief Instantánea no vacía con bloques compartidos.
#[derive(Clone, PartialEq, Eq)]
pub struct Animacion {
    fotogramas: Vec<Capas>,
    fps: u32,
    marcas: Vec<Marca>,
}

/// @brief Identificador generacional de un fotograma dentro del canal.
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub struct IdFotograma(usize, usize);

/// @brief Fotograma editable con serie generacional y pila de capas.
#[derive(Clone)]
struct Fotograma {
    serie: usize,
    base: Capas,
}

/// @brief Secuencia ordenada de fotogramas del documento.
struct Canal {
    fotogramas: Vec<Fotograma>,
}

/// @brief Documento con un canal inicial cuyos identificadores no se reutilizan.
pub struct Documento {
    pub(super) serie_capa: u32,
    secuencia: usize,
    orden: Vec<usize>,
    canal: Canal,
    pub(super) marcas: Vec<Marca>,
}
fn validar_marcas(marcas: impl IntoIterator<Item = Marca>) -> Result<(), Error> {
    let mut largos = [0usize; MAX_PISTAS as usize];
    let mut siguiente = 0;
    for marca in marcas {
        let largo = largos
            .get_mut(usize::from(marca.pista))
            .ok_or(Error::DatosInvalidos)?;
        if *largo == 0 {
            if marca.pista != siguiente || marca.unir {
                return Err(Error::DatosInvalidos);
            }
            siguiente += 1;
        } else if marca.oculta {
            return Err(Error::DatosInvalidos);
        }
        *largo += 1 + usize::from(marca.espacio);
        if *largo > MAX_FOTOGRAMAS {
            return Err(Error::DatosInvalidos);
        }
    }
    Ok(())
}

impl From<Capas> for Animacion {
    fn from(capas: Capas) -> Self {
        Self {
            fotogramas: vec![capas],
            fps: FPS_INICIALES,
            marcas: vec![Marca::default()],
        }
    }
}

impl Animacion {
    /// @brief Una marca por fotograma en orden de la instantánea.
    pub fn marcas(&self) -> &[Marca] {
        &self.marcas
    }

    /// @brief Valida índices de pista, duración y correspondencia con los dibujos.
    pub fn con_marcas(mut self, marcas: Vec<Marca>) -> Result<Self, Error> {
        if marcas.len() != self.fotogramas.len() {
            return Err(Error::DatosInvalidos);
        }
        validar_marcas(marcas.iter().copied())?;
        self.marcas = marcas;
        Ok(self)
    }

    /// @brief Valida frecuencia, cantidad y dimensiones de la secuencia.
    /// @param fps Fotogramas por segundo entre 1 y 120.
    /// @return Secuencia válida o error de datos.
    pub fn crear(fotogramas: Vec<Capas>, fps: u32) -> Result<Self, Error> {
        if !(1..=MAX_FOTOGRAMAS).contains(&fotogramas.len())
            || !(1..=120).contains(&fps)
            || fotogramas
                .iter()
                .any(|f| f.dimensiones() != fotogramas[0].dimensiones())
        {
            return Err(Error::DatosInvalidos);
        }
        Ok(Self {
            marcas: vec![Marca::default(); fotogramas.len()],
            fotogramas,
            fps,
        })
    }
    /// @brief Pilas en orden temporal.
    pub fn fotogramas(&self) -> &[Capas] {
        &self.fotogramas
    }
    /// @brief Fotogramas por segundo.
    pub fn fps(&self) -> u32 {
        self.fps
    }
    /// @brief Tamaño común del lienzo.
    pub fn dimensiones(&self) -> Dimensiones {
        self.fotogramas[0].dimensiones()
    }
}

impl Documento {
    pub(super) fn validar_tiempos(&self) -> Result<(), Error> {
        validar_marcas(self.orden.iter().map(|&i| self.marcas[i]))
    }

    /// @brief Prepara la eliminación de una selección de una sola pista.
    pub(super) fn sin_fotogramas(
        &self,
        seleccion: &[IdFotograma],
        actual: IdFotograma,
        limite: usize,
    ) -> Result<(Self, IdFotograma, usize), Error> {
        let tiempo = self.posicion(actual)?;
        let pista = self.marcas[actual.0].pista;
        let mut quitar = [false; MAX_FOTOGRAMAS];
        for &id in seleccion {
            self.capas(id)?;
            if self.marcas[id.0].pista != pista {
                return Err(Error::DatosInvalidos);
            }
            quitar[id.0] = true;
        }
        let mut bytes = self.contar_fotogramas()
            * (size_of::<Fotograma>() + size_of::<Marca>() + size_of::<usize>());
        for (i, f) in self.canal.fotogramas.iter().enumerate() {
            for capa in f.base.lista() {
                let bloques = capa.pixeles.contar_bloques();
                bytes += size_of::<super::EntradaCapa>()
                    + bloques * if quitar[i] { super::BYTES_BLOQUE } else { 64 };
                bytes += capa
                    .deformacion
                    .as_ref()
                    .map_or(0, |pose| size_of_val(pose.cambios()));
            }
            if bytes > limite {
                return Err(Error::PresupuestoInsuficiente);
            }
        }
        let vacia = !self
            .orden
            .iter()
            .any(|&i| self.marcas[i].pista == pista && !quitar[i]);
        let mut retirados = [0u16; MAX_FOTOGRAMAS];
        for (t, id) in self
            .recorrer_pista(pista, 0..self.duracion(pista))
            .enumerate()
        {
            if let Some(id) = id
                && quitar[id.0]
            {
                let fin = t + 1 + usize::from(self.marcas[id.0].espacio);
                retirados[t..fin].fill(1);
            }
        }
        if vacia {
            retirados[0] = 0;
        }
        let mut acumulado = 0;
        for retirado in &mut retirados {
            acumulado += *retirado;
            *retirado = acumulado;
        }
        let desplazar =
            |t: u32| t.saturating_sub(u32::from(retirados[(t as usize).min(MAX_FOTOGRAMAS - 1)]));
        let mut grupo_nuevo = true;
        let mut primera = true;
        let oculta = !self.visible(pista);
        let mut nuevo = Self {
            secuencia: self.secuencia,
            serie_capa: self.serie_capa,
            orden: Vec::new(),
            marcas: Vec::new(),
            canal: Canal {
                fotogramas: Vec::new(),
            },
        };
        let cantidad = self.contar_fotogramas();
        nuevo
            .orden
            .try_reserve_exact(cantidad)
            .map_err(|_| Error::SinMemoria)?;
        nuevo
            .marcas
            .try_reserve_exact(cantidad)
            .map_err(|_| Error::SinMemoria)?;
        nuevo
            .canal
            .fotogramas
            .try_reserve_exact(cantidad)
            .map_err(|_| Error::SinMemoria)?;
        for canal in 0..self.pistas() {
            for &i in self
                .orden
                .iter()
                .filter(|&&i| self.marcas[i].pista == canal)
            {
                let original = &self.canal.fotogramas[i];
                let mut marca = self.marcas[i];
                let mut reemplazar = false;
                if marca.pista == pista {
                    grupo_nuevo |= !marca.unir;
                    reemplazar = vacia && primera;
                    if quitar[i] && !reemplazar {
                        continue;
                    }
                    marca.unir = !primera && !grupo_nuevo;
                    marca.oculta = primera && oculta;
                    primera = false;
                    grupo_nuevo = false;
                }
                let mut foto = if reemplazar {
                    marca.espacio = 0;
                    nuevo.secuencia = nuevo.secuencia.checked_add(1).ok_or(Error::SinMemoria)?;
                    Fotograma {
                        serie: nuevo.secuencia,
                        base: Capas::inicial(Capa::crear(original.base.dimensiones())),
                    }
                } else {
                    original.clone()
                };
                for capa in &mut foto.base.lista {
                    if let Some(exposicion) = capa.exposicion {
                        capa.exposicion = Some(super::Exposicion::crear(
                            desplazar(exposicion.inicio()),
                            desplazar(exposicion.fin()),
                        )?);
                    }
                }
                nuevo.orden.push(nuevo.marcas.len());
                nuevo.marcas.push(marca);
                nuevo.canal.fotogramas.push(foto);
            }
        }
        nuevo.validar_tiempos()?;
        let fin = tiempo.min(nuevo.duracion(pista) - 1);
        let destino = nuevo
            .recorrer_pista(pista, 0..fin + 1)
            .flatten()
            .last()
            .ok_or(Error::DatosInvalidos)?;
        Ok((nuevo, destino, bytes))
    }

    pub(super) fn intercambiar(&mut self, otra: &mut Self) {
        let secuencia = self.secuencia.max(otra.secuencia);
        let serie_capa = self.serie_capa.max(otra.serie_capa);
        std::mem::swap(self, otra);
        self.secuencia = secuencia;
        self.serie_capa = serie_capa;
    }

    /// @brief Desplaza un dibujo entre dos tiempos sin mover espacios, grupos ni otras pistas.
    pub(super) fn mover(&mut self, id: IdFotograma, destino: usize) -> Result<(), Error> {
        let origen = self.posicion(id)?;
        let pista = self.marcas[id.0].pista;
        let final_id = self
            .en_tiempo(pista, destino)
            .ok_or(Error::DatosInvalidos)?;
        let mut anterior = None;
        for paso in 0..self.orden.len() {
            let i = if origen < destino {
                paso
            } else {
                self.orden.len() - 1 - paso
            };
            let actual = self.orden[i];
            if self.marcas[actual].pista != pista {
                continue;
            }
            if let Some(j) = anterior {
                self.marcas.swap(id.0, actual);
                self.orden.swap(j, i);
            } else if actual != id.0 {
                continue;
            }
            if actual == final_id.0 {
                break;
            }
            anterior = Some(i);
        }
        Ok(())
    }

    /// @brief Marcas por índice estable de almacenamiento.
    pub fn marcas(&self) -> &[Marca] {
        &self.marcas
    }

    /// @brief Índice temporal dentro de la pista.
    pub fn posicion(&self, id: IdFotograma) -> Result<usize, Error> {
        self.capas(id)?;
        let pista = self.marcas[id.0].pista;
        Ok(self
            .orden
            .iter()
            .copied()
            .take_while(|&i| i != id.0)
            .map(|i| &self.marcas[i])
            .filter(|m| m.pista == pista)
            .map(|m| 1 + usize::from(m.espacio))
            .sum())
    }

    /// @brief Número de pistas, incluyendo ocultas.
    pub fn pistas(&self) -> u8 {
        self.marcas.iter().map(|m| m.pista).max().unwrap_or(0) + 1
    }

    /// @brief Duración de la pista en tiempos.
    pub fn duracion(&self, pista: u8) -> usize {
        self.marcas
            .iter()
            .filter(|m| m.pista == pista)
            .map(|m| 1 + usize::from(m.espacio))
            .sum()
    }

    /// @brief Cuenta dibujos entre dos tiempos, excluidos extremos y huecos.
    pub fn intermedios(&self, pista: u8, a: usize, b: usize) -> usize {
        self.progresos_intermedios(pista, a, b, 0).count()
    }

    /// @brief Calcula el tiempo normalizado de cada dibujo en orden cronológico.
    /// @param cantidad Dibujos que se insertarán si el tramo está vacío.
    /// @return Progresos entre ambos extremos, incluidos los huecos en la duración.
    pub fn progresos_intermedios(
        &self,
        pista: u8,
        a: usize,
        b: usize,
        cantidad: usize,
    ) -> impl Iterator<Item = f64> + '_ {
        let inicio = a.min(b);
        let fin = a.max(b);
        let distancia = fin - inicio;
        let mut tiempo = 0;
        let mut existentes = self
            .orden
            .iter()
            .map(|&i| self.marcas[i])
            .filter(move |m| m.pista == pista)
            .filter_map(move |m| {
                let posicion = tiempo;
                tiempo += 1 + usize::from(m.espacio);
                (inicio < posicion && posicion < fin)
                    .then(|| (posicion - inicio) as f64 / distancia as f64)
            })
            .peekable();
        let nuevos = if distancia > 0 && existentes.peek().is_none() {
            cantidad
        } else {
            0
        };
        // La primera inserción ocupa la posición anterior del extremo final.
        existentes.chain(
            (0..nuevos)
                .map(move |k| (distancia as f64 + k as f64) / (distancia as f64 + nuevos as f64)),
        )
    }

    /// @brief Recorre tiempos contiguos sin buscar desde cero por cada columna.
    /// @param rango Tiempos visibles, con extremo final excluido.
    /// @return Una identidad por tiempo o None en los huecos.
    pub fn recorrer_pista(
        &self,
        pista: u8,
        rango: std::ops::Range<usize>,
    ) -> impl Iterator<Item = Option<IdFotograma>> + '_ {
        let mut dibujos = self
            .orden
            .iter()
            .copied()
            .filter(move |&i| self.marcas[i].pista == pista);
        let mut siguiente = 0;
        rango.map(move |t| {
            while siguiente <= t {
                let i = dibujos.next()?;
                let actual = siguiente;
                siguiente += 1 + usize::from(self.marcas[i].espacio);
                if t == actual {
                    return self.fotograma(i).ok();
                }
            }
            None
        })
    }

    /// @brief Devuelve el dibujo que empieza en el tiempo indicado o None en un espacio.
    pub fn en_tiempo(&self, pista: u8, mut tiempo: usize) -> Option<IdFotograma> {
        for (i, m) in self
            .orden
            .iter()
            .map(|&i| (i, &self.marcas[i]))
            .filter(|(_, m)| m.pista == pista)
        {
            if tiempo == 0 {
                return self.fotograma(i).ok();
            }
            tiempo = tiempo.checked_sub(1 + usize::from(m.espacio))?;
        }
        None
    }

    /// @brief Intervalo temporal del grupo, con extremo final excluido.
    pub fn grupo(&self, id: IdFotograma) -> Result<std::ops::Range<usize>, Error> {
        self.capas(id)?;
        let pista = self.marcas[id.0].pista;
        let mut encontrado = false;
        let mut inicio = 0;
        let mut tiempo = 0;
        for (i, m) in self
            .orden
            .iter()
            .map(|&i| (i, &self.marcas[i]))
            .filter(|(_, m)| m.pista == pista)
        {
            if !m.unir {
                if encontrado {
                    break;
                }
                inicio = tiempo;
            }
            encontrado |= i == id.0;
            tiempo += 1 + usize::from(m.espacio);
        }
        Ok(inicio..tiempo)
    }

    /// @brief Primera marca del canal.
    pub fn inicio_pista(&self, pista: u8) -> Option<usize> {
        self.orden
            .iter()
            .copied()
            .find(|&i| self.marcas[i].pista == pista)
    }

    /// @brief Estado de presentación compartido por toda la pista.
    pub fn visible(&self, pista: u8) -> bool {
        self.inicio_pista(pista)
            .is_some_and(|i| !self.marcas[i].oculta)
    }

    /// @brief Reconstruye identificadores locales al cargar un canal.
    pub fn desde_animacion(animacion: &Animacion) -> Self {
        let mut doc = Self::desde_capas(animacion.fotogramas[0].clone());
        for base in animacion.fotogramas.iter().skip(1) {
            doc.orden.push(doc.canal.fotogramas.len());
            doc.secuencia += 1;
            for capa in base.lista() {
                doc.serie_capa = doc.serie_capa.max(capa.id.0);
            }
            doc.canal.fotogramas.push(Fotograma {
                serie: doc.secuencia,
                base: base.clone(),
            });
        }
        doc.marcas.clone_from(&animacion.marcas);
        doc
    }
    /// @brief Captura el canal sin copiar muestras RGBA.
    pub fn capturar(&self, fps: u32) -> Result<Animacion, Error> {
        Animacion::crear(
            self.orden
                .iter()
                .map(|&i| self.canal.fotogramas[i].base.clone())
                .collect(),
            fps,
        )?
        .con_marcas(self.orden.iter().map(|&i| self.marcas[i]).collect())
    }
    /// @brief Compara con el último guardado sin clonar el canal.
    pub fn coincide(&self, base: &Animacion, fps: u32) -> bool {
        fps == base.fps
            && self
                .orden
                .iter()
                .map(|&i| self.marcas[i])
                .eq(base.marcas.iter().copied())
            && self
                .orden
                .iter()
                .map(|&i| &self.canal.fotogramas[i].base)
                .eq(&base.fotogramas)
    }
    /// @brief Resuelve una posición desde cero a su identidad vigente.
    pub fn fotograma(&self, indice: usize) -> Result<IdFotograma, Error> {
        self.canal
            .fotogramas
            .get(indice)
            .map(|f| IdFotograma(indice, f.serie))
            .ok_or(Error::FotogramaInexistente)
    }

    /// @brief Construye un documento con un fotograma transparente inicial.
    /// @param dimensiones Tamaño del lienzo en píxeles.
    /// @return Documento inicializado.
    #[must_use]
    pub fn crear(dimensiones: Dimensiones) -> Self {
        Self::desde_capas(Capas::inicial(Capa::crear(dimensiones)))
    }

    /// @brief Construye un documento a partir de una colección de capas validada.
    /// @param base Capas del fotograma inicial.
    /// @return Documento con serie de capa sincronizada.
    pub fn desde_capas(base: Capas) -> Self {
        let serie_capa = base.lista().iter().map(|c| c.id.0).max().unwrap_or(1);
        let inicial = Fotograma { serie: 0, base };
        Self {
            serie_capa,
            secuencia: 0,
            orden: vec![0],
            marcas: vec![Marca::default()],
            canal: Canal {
                fotogramas: vec![inicial],
            },
        }
    }

    /// @brief Devuelve el identificador del primer fotograma, siempre presente.
    /// @return Identificador del fotograma inicial.
    #[must_use]
    pub fn primero(&self) -> IdFotograma {
        IdFotograma(0, self.canal.fotogramas[0].serie)
    }

    /// @brief Cuenta los fotogramas actuales del canal.
    /// @return Número de fotogramas.
    #[must_use]
    pub fn contar_fotogramas(&self) -> usize {
        self.canal.fotogramas.len()
    }

    /// @brief Obtiene la capa activa de un fotograma en modo lectura.
    /// @param id Identificador del fotograma.
    /// @return Referencia a la capa activa o `Error::FotogramaInexistente`.
    pub fn obtener_capa(&self, id: IdFotograma) -> Result<&Capa, Error> {
        Ok(&self.capas(id)?.activa().pixeles)
    }

    /// @brief Devuelve las capas de un fotograma en orden de composición.
    /// @param id Identificador del fotograma.
    /// @return Referencia a `Capas` o `Error::FotogramaInexistente`.
    pub fn capas(&self, id: IdFotograma) -> Result<&Capas, Error> {
        self.canal
            .fotogramas
            .get(id.0)
            .filter(|f| f.serie == id.1)
            .map(|f| &f.base)
            .ok_or(Error::FotogramaInexistente)
    }

    /// @brief Obtiene acceso exclusivo a la capa activa del fotograma.
    /// @param id Identificador del fotograma.
    /// @return Referencia mutable a la capa activa o `Error::FotogramaInexistente`.
    pub fn editar_capa(&mut self, id: IdFotograma) -> Result<&mut Capa, Error> {
        Ok(self.editar_capas(id)?.editar())
    }

    /// @brief Obtiene acceso mutable a la pila de capas del fotograma.
    /// @param id Identificador del fotograma.
    /// @return Referencia mutable a `Capas` o `Error::FotogramaInexistente`.
    pub(super) fn editar_capas(&mut self, id: IdFotograma) -> Result<&mut Capas, Error> {
        self.canal
            .fotogramas
            .get_mut(id.0)
            .filter(|f| f.serie == id.1)
            .map(|f| &mut f.base)
            .ok_or(Error::FotogramaInexistente)
    }

    /// @brief Duplica un fotograma compartiendo bloques mediante copia al escribir.
    /// @param id Fotograma origen a duplicar.
    /// @return Identificador del nuevo fotograma o error de memoria/existencia.
    pub fn duplicar_fotograma(&mut self, id: IdFotograma) -> Result<IdFotograma, Error> {
        self.agregar(id, Some(self.capas(id)?.activa().id), false)
    }

    pub(super) fn agregar(
        &mut self,
        id: IdFotograma,
        activa: Option<IdCapa>,
        nueva_pista: bool,
    ) -> Result<IdFotograma, Error> {
        if self.contar_fotogramas() >= MAX_FOTOGRAMAS {
            return Err(Error::PresupuestoInsuficiente);
        }
        let serie = self.secuencia.checked_add(1).ok_or(Error::SinMemoria)?;
        let nuevo = IdFotograma(self.contar_fotogramas(), serie);
        self.anexar(id, nuevo, activa, nueva_pista)?;
        self.secuencia = serie;
        Ok(nuevo)
    }

    /// @brief Anexa una copia del fotograma con identificador y capa activa dados.
    /// @param id Fotograma origen.
    /// @param nuevo Identificador asignado al fotograma anexado.
    /// @param activa Capa de la copia o None para un fotograma vacío.
    /// @return `Ok(())` o error de existencia, capa o memoria.
    pub(super) fn anexar(
        &mut self,
        id: IdFotograma,
        nuevo: IdFotograma,
        activa: Option<IdCapa>,
        nueva_pista: bool,
    ) -> Result<(), Error> {
        let origen = self.capas(id)?;
        let pista = if nueva_pista {
            self.pistas()
        } else {
            self.marcas[id.0].pista
        };
        if pista >= MAX_PISTAS || self.duracion(pista) >= MAX_FOTOGRAMAS {
            return Err(Error::PresupuestoInsuficiente);
        }
        let base = if let Some(activa) = activa {
            let mut copia = origen.clone();
            copia.seleccionar(activa)?;
            copia
        } else {
            Capas::inicial(Capa::crear(origen.dimensiones()))
        };
        self.orden.try_reserve(1).map_err(|_| Error::SinMemoria)?;
        self.marcas.try_reserve(1).map_err(|_| Error::SinMemoria)?;
        let fotogramas = &mut self.canal.fotogramas;
        fotogramas.try_reserve(1).map_err(|_| Error::SinMemoria)?;
        self.orden.push(fotogramas.len());
        self.marcas.push(Marca {
            pista,
            ..Marca::default()
        });
        fotogramas.push(Fotograma {
            base,
            serie: nuevo.1,
        });
        Ok(())
    }

    /// @brief Retira el último fotograma anexado al deshacer una duplicación.
    pub(super) fn retirar_ultimo(&mut self) {
        self.canal.fotogramas.pop();
        self.marcas.pop();
        self.orden.pop();
    }
}

impl IdFotograma {
    /// @brief Índice estable de almacenamiento, independiente del tiempo.
    pub fn indice(self) -> usize {
        self.0
    }
}
