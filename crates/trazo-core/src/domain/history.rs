//! @file history.rs
//! @brief Historial incremental por diferencias XOR con presupuesto acotado.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use super::document::{Insercion, Lote, Marca, Traslado};
use super::layers::Edicion;
use super::tile::{Bloque, Clave};
use super::{AccionCapa, Documento, Error, IdCapa, IdFotograma, LADO_BLOQUE_PX, Pixel};

/// @brief Longitud exacta en bytes de un bloque RGBA8 sin comprimir.
pub const BYTES_BLOQUE: usize = (LADO_BLOQUE_PX * LADO_BLOQUE_PX) as usize * size_of::<Pixel>();

/// @brief Puerto de compresión sin pérdida para diferencias de tamaño fijo.
pub trait Compresor {
    /// @brief Comprime un bloque de diferencias si reduce su longitud.
    /// @param datos Bloque de entrada de longitud `BYTES_BLOQUE`.
    /// @return `Ok(Some(vec))` si ahorra espacio, `Ok(None)` en caso contrario, o `Error`.
    fn comprimir(&self, datos: &[u8]) -> Result<Option<Vec<u8>>, Error>;

    /// @brief Descomprime datos exactamente sobre el búfer destino.
    /// @param datos Flujo comprimido.
    /// @param destino Búfer de salida de longitud `BYTES_BLOQUE`.
    /// @return `Ok(())` o `Error::DatosInvalidos` / `Error::LongitudInvalida`.
    fn descomprimir(&self, datos: &[u8], destino: &mut [u8]) -> Result<(), Error>;
}

/// @brief Adaptador nulo que conserva diferencias sin comprimir.
pub struct SinCompresion;
impl Compresor for SinCompresion {
    fn comprimir(&self, _datos: &[u8]) -> Result<Option<Vec<u8>>, Error> {
        Ok(None)
    }
    fn descomprimir(&self, _datos: &[u8], _destino: &mut [u8]) -> Result<(), Error> {
        Err(Error::DatosInvalidos)
    }
}

/// @brief Diferencia XOR de un bloque, cruda o comprimida.
struct Diferencia {
    clave: Clave,
    datos: Box<[u8]>,
}

/// @brief Operación reversible registrada en la cola de historial.
enum Paso {
    Interpolar(Box<Lote>),
    Insertar(Box<Insercion>),
    Trasladar(Box<Traslado>, usize),
    Eliminar(Box<Documento>, IdFotograma, IdFotograma, usize),
    Trazo(IdFotograma, IdCapa, Vec<Diferencia>),
    Capas(IdFotograma, Box<Edicion>),
    Anexo(IdFotograma, IdFotograma, Option<IdCapa>, bool),
    Mover(IdFotograma, usize, usize),
    Tiempo(IdFotograma, Marca, Marca),
}

/// @brief Propietario exclusivo del documento durante la edición con historial.
pub struct Editor<C> {
    documento: Documento,
    compresor: C,
    pasos: VecDeque<Paso>,
    cursor: usize,
    limite_bytes: usize,
    usados: usize,
}

impl Paso {
    /// @brief Calcula el coste aproximado en bytes del paso y sus diferencias.
    /// @return Bytes contados contra el presupuesto del historial.
    fn memoria_bytes(&self) -> usize {
        size_of::<Self>()
            + match self {
                Self::Interpolar(lote) => lote.memoria_bytes(),
                Self::Insertar(_) => size_of::<Insercion>(),
                Self::Trasladar(_, bytes) => *bytes,
                Self::Eliminar(_, _, _, bytes) => *bytes,
                Self::Mover(..) | Self::Anexo(..) | Self::Tiempo(..) => 0,
                Self::Capas(_, edicion) => edicion.memoria_bytes(),
                Self::Trazo(_, _, lista) => {
                    lista.capacity() * size_of::<Diferencia>()
                        + lista.iter().map(|d| d.datos.len()).sum::<usize>()
                }
            }
    }
}

impl<C: Compresor> Editor<C> {
    /// @brief Inserta entre vecinos o sustituye solo las poses existentes en un paso.
    pub fn interpolar(
        &mut self,
        origen: IdFotograma,
        destino: IdFotograma,
        cantidad: usize,
        curva: super::Interpolacion,
        confirmar: bool,
    ) -> Result<IdFotograma, Error> {
        self.interpolar_con_trayectoria(
            origen,
            destino,
            cantidad,
            curva,
            curva.trayectoria_por_defecto(),
            confirmar,
        )
    }

    /// @brief Inserta o actualiza poses combinando curva temporal y trayectoria espacial.
    /// @param origen Fotograma de referencia cuya capa activa define la pose.
    /// @param destino Fotograma extremo opuesto en la misma pista.
    /// @param cantidad Cantidad a insertar cuando no hay dibujos intermedios.
    /// @param curva Curva temporal (ritmo).
    /// @param trayectoria Camino espacial (`Lineal`, `Giro` o `CatmullRom`).
    /// @param confirmar Autoriza reemplazar poses intermedias existentes.
    /// @return Identificador del fotograma inicial del tramo o `Error`.
    pub fn interpolar_con_trayectoria(
        &mut self,
        origen: IdFotograma,
        destino: IdFotograma,
        cantidad: usize,
        curva: super::Interpolacion,
        trayectoria: super::Trayectoria,
        confirmar: bool,
    ) -> Result<IdFotograma, Error> {
        let lote = Lote::preparar(
            &self.documento,
            origen,
            destino,
            cantidad,
            curva,
            trayectoria,
            confirmar,
            self.limite_bytes.saturating_sub(size_of::<Paso>()),
        )?;
        let inicio = lote.inicio;
        let mut paso = Paso::Interpolar(Box::new(lote));
        self.reservar(paso.memoria_bytes())?;
        Self::aplicar(&mut self.documento, &self.compresor, &mut paso, true)?;
        self.registrar(paso);
        Ok(inicio)
    }
    /// @brief Crea un editor con presupuesto de historial en ambas direcciones.
    /// @param documento Documento administrado en exclusiva.
    /// @param compresor Estrategia de compresión para bloques XOR.
    /// @param limite_bytes Presupuesto máximo de pasos vivos en bytes.
    /// @return Editor inicializado con historial vacío.
    pub fn crear(documento: Documento, compresor: C, limite_bytes: usize) -> Self {
        Self {
            documento,
            compresor,
            pasos: VecDeque::new(),
            cursor: 0,
            limite_bytes,
            usados: 0,
        }
    }

    /// @brief Devuelve acceso de solo lectura al estado confirmado del documento.
    /// @return Referencia inmutable al documento.
    pub fn documento(&self) -> &Documento {
        &self.documento
    }

    /// @brief Devuelve los bytes ocupados por pasos vivos, sin espacio libre ni asignador.
    /// @return Memoria contabilizada en bytes.
    pub fn memoria_bytes(&self) -> usize {
        self.usados
    }

    /// @brief Valida presupuesto y reserva una ranura en la cola antes de mutar.
    /// @param bytes Coste estimado del paso a registrar.
    /// @return `Ok(())` o `Error::PresupuestoInsuficiente` / `Error::SinMemoria`.
    fn reservar(&mut self, bytes: usize) -> Result<(), Error> {
        if bytes > self.limite_bytes {
            return Err(Error::PresupuestoInsuficiente);
        }
        self.pasos.try_reserve(1).map_err(|_| Error::SinMemoria)
    }

    /// @brief Descarta la rama futura, evacúa pasos antiguos si excede el límite y registra `paso`.
    /// @param paso Paso ya aplicado al documento.
    fn registrar(&mut self, paso: Paso) {
        for descartado in self.pasos.drain(self.cursor..) {
            self.usados -= descartado.memoria_bytes();
        }
        let bytes = paso.memoria_bytes();
        while self.usados > self.limite_bytes - bytes {
            if let Some(antiguo) = self.pasos.pop_front() {
                self.usados -= antiguo.memoria_bytes();
            }
        }
        self.usados += bytes;
        self.pasos.push_back(paso);
        self.cursor = self.pasos.len();
    }

    /// @brief Cambia la capa activa sin descartar la rama de rehacer.
    /// @param id Fotograma objetivo.
    /// @param capa Identificador de la capa a seleccionar.
    /// @return `Ok(())` o error de existencia/capa.
    pub fn seleccionar_capa(&mut self, id: IdFotograma, capa: IdCapa) -> Result<(), Error> {
        self.documento.editar_capas(id)?.seleccionar(capa)
    }

    /// @brief Aplica una acción estructural o de propiedad sobre la capa activa como un paso.
    /// @param id Fotograma objetivo.
    /// @param accion Acción a ejecutar sobre la capa activa.
    /// @return `Ok(true)` si hubo cambio, `Ok(false)` si fue inocua, o `Error`.
    pub fn cambiar_capa(&mut self, id: IdFotograma, accion: AccionCapa) -> Result<bool, Error> {
        let Some(edicion) = self
            .documento
            .capas(id)?
            .preparar(accion, self.documento.serie_capa)?
        else {
            return Ok(false);
        };
        let serie = edicion.nueva_serie();
        let mut paso = Paso::Capas(id, Box::new(edicion));
        self.reservar(paso.memoria_bytes())?;
        Self::aplicar(&mut self.documento, &self.compresor, &mut paso, true)?;
        if let Some(nueva) = serie {
            self.documento.serie_capa = nueva;
        }
        self.registrar(paso);
        Ok(true)
    }

    /// @brief Duplica un fotograma compartiendo bloques y registra solo identificadores.
    /// @param id Fotograma origen.
    /// @return Identificador del nuevo fotograma o `Error`.
    pub fn duplicar_fotograma(&mut self, id: IdFotograma) -> Result<IdFotograma, Error> {
        self.anexar(id, Some(self.documento.capas(id)?.activa().id), false)
    }

    /// @brief Anexa un fotograma transparente como un paso reversible.
    /// @param id Posición de retorno al deshacer.
    /// @return Identidad nueva o error sin cambios.
    pub fn crear_fotograma(&mut self, id: IdFotograma) -> Result<IdFotograma, Error> {
        self.anexar(id, None, false)
    }

    /// @brief Añade una pista con un dibujo vacío y retorno al origen.
    pub fn crear_pista(&mut self, id: IdFotograma) -> Result<IdFotograma, Error> {
        self.anexar(id, None, true)
    }

    /// @brief Elimina dibujos de una pista y conserva un dibujo vacío si se elimina toda.
    /// @return Identidad del dibujo que queda bajo el cabezal o del anterior más cercano.
    pub fn eliminar_fotogramas(
        &mut self,
        seleccion: &[IdFotograma],
        actual: IdFotograma,
    ) -> Result<IdFotograma, Error> {
        if seleccion.is_empty() {
            return Err(Error::DatosInvalidos);
        }
        let limite = self.limite_bytes.saturating_sub(size_of::<Paso>());
        let (mut alterno, destino, bytes) =
            self.documento.sin_fotogramas(seleccion, actual, limite)?;
        self.reservar(size_of::<Paso>() + bytes)?;
        self.documento.intercambiar(&mut alterno);
        self.registrar(Paso::Eliminar(Box::new(alterno), actual, destino, bytes));
        Ok(destino)
    }

    /// @brief Inserta un fotograma vacío junto a la referencia con un solo paso de historial.
    /// @param despues Inserta después si es verdadero y antes en caso contrario.
    /// @return Identidad del fotograma nuevo.
    pub fn insertar_fotograma(
        &mut self,
        referencia: IdFotograma,
        despues: bool,
    ) -> Result<IdFotograma, Error> {
        self.registrar_insercion(self.documento.preparar_insercion(referencia, despues)?)
    }

    /// @brief Crea un dibujo vacío en un hueco existente sin desplazar las exposiciones.
    /// @param tiempo Posición vacía desde cero en la pista.
    /// @return Identidad del dibujo nuevo.
    pub fn ocupar_hueco(&mut self, pista: u8, tiempo: usize) -> Result<IdFotograma, Error> {
        self.registrar_insercion(self.documento.preparar_hueco(pista, tiempo)?)
    }

    fn registrar_insercion(&mut self, insercion: Insercion) -> Result<IdFotograma, Error> {
        self.reservar(size_of::<Paso>() + size_of::<Insercion>())?;
        self.documento.aplicar_insercion(&insercion, true)?;
        let nuevo = insercion.nuevo;
        self.registrar(Paso::Insertar(Box::new(insercion)));
        Ok(nuevo)
    }

    /// @brief Mueve un dibujo a otra pista sin cambiar su identidad ni materializar sus píxeles.
    /// @param tiempo Celda de destino desde cero.
    /// @param despues Inserta tras la celda cuando contiene otro dibujo.
    pub fn mover_entre_pistas(
        &mut self,
        id: IdFotograma,
        pista: u8,
        tiempo: usize,
        despues: bool,
    ) -> Result<(), Error> {
        self.mover_entre_canales(id, &[id], pista, tiempo, despues)
    }

    /// @brief Traslada una selección a otro canal como una operación reversible.
    /// @param id Fotograma del gesto, que también debe pertenecer a la selección.
    /// @param tiempo Celda del canal de destino desde cero.
    /// @param despues Inserta después si el destino está ocupado.
    pub fn mover_entre_canales(
        &mut self,
        id: IdFotograma,
        seleccion: &[IdFotograma],
        canal: u8,
        tiempo: usize,
        despues: bool,
    ) -> Result<(), Error> {
        let traslado = self
            .documento
            .preparar_traslado(id, seleccion, canal, tiempo, despues)?;
        self.registrar_traslado(traslado)
    }

    /// @brief Traslada un grupo a un borde de otro grupo en el mismo canal o en otro.
    pub fn mover_grupo(
        &mut self,
        id: IdFotograma,
        canal: u8,
        tiempo: usize,
        despues: bool,
    ) -> Result<bool, Error> {
        let Some(traslado) = self
            .documento
            .preparar_traslado_grupo(id, canal, tiempo, despues)?
        else {
            return Ok(false);
        };
        self.registrar_traslado(traslado)?;
        Ok(true)
    }

    fn registrar_traslado(&mut self, mut traslado: Traslado) -> Result<(), Error> {
        let bytes = traslado.memoria_bytes().max(self.documento.memoria_orden());
        self.reservar(size_of::<Paso>() + bytes)?;
        self.documento.aplicar_traslado(&mut traslado, true)?;
        self.registrar(Paso::Trasladar(Box::new(traslado), bytes));
        Ok(())
    }

    /// @brief Reordena un dibujo dentro de su pista en un paso reversible.
    /// @param destino Tiempo ocupado, contado desde cero.
    /// @return Indica si cambió el orden.
    pub fn mover_fotograma(&mut self, id: IdFotograma, destino: usize) -> Result<bool, Error> {
        let desde = self.documento.posicion(id)?;
        if desde == destino {
            return Ok(false);
        }
        self.reservar(size_of::<Paso>())?;
        self.documento.mover(id, destino)?;
        self.registrar(Paso::Mover(id, desde, destino));
        Ok(true)
    }

    /// @brief Cambia el grupo, el espacio o la visibilidad en un paso reversible.
    pub fn cambiar_marca(&mut self, id: IdFotograma, nueva: Marca) -> Result<bool, Error> {
        self.documento.capas(id)?;
        let i = id.indice();
        let anterior = self.documento.marcas[i];
        if nueva.pista != anterior.pista {
            return Err(Error::DatosInvalidos);
        }
        if nueva == anterior {
            return Ok(false);
        }
        self.reservar(size_of::<Paso>())?;
        self.documento.marcas[i] = nueva;
        if let Err(error) = self.documento.validar_tiempos() {
            self.documento.marcas[i] = anterior;
            return Err(error);
        }
        self.registrar(Paso::Tiempo(id, anterior, nueva));
        Ok(true)
    }

    fn anexar(
        &mut self,
        id: IdFotograma,
        activa: Option<IdCapa>,
        nueva_pista: bool,
    ) -> Result<IdFotograma, Error> {
        self.reservar(size_of::<Paso>())?;
        let copia = self.documento.agregar(id, activa, nueva_pista)?;
        self.registrar(Paso::Anexo(id, copia, activa, nueva_pista));
        Ok(copia)
    }

    /// @brief Confirma un lote de píxeles en la capa activa como un único paso reversible.
    /// @param id Fotograma objetivo.
    /// @param muestras Secuencia de `(x, y, Pixel)`; un lote sin efecto conserva rehacer.
    /// @return `Ok(true)` si modificó píxeles, `Ok(false)` sin cambios, o `Error`.
    pub fn trazar(
        &mut self,
        id: IdFotograma,
        muestras: impl IntoIterator<Item = (u32, u32, Pixel)>,
    ) -> Result<bool, Error> {
        let activa = self.documento.capas(id)?.activa();
        if activa.bloqueada
            || activa.movimiento.is_some()
            || activa.deformacion.is_some()
            || !activa.visible
            || !self
                .documento
                .visible(self.documento.marcas[id.indice()].pista)
            || !activa.activa_en_fotograma(self.documento.posicion(id)? as u32)
        {
            return Err(Error::CapaInvalida);
        }
        let capa = &activa.pixeles;
        let mut bloques = HashMap::new();
        for (x, y, color) in muestras {
            let (clave, indice) = capa.localizar(x, y)?;
            let anterior = capa.leer_pixel(x, y)?;
            let nuevo = if color[3] == 0 { [0; 4] } else { color };
            if !bloques.contains_key(&clave) {
                if anterior == nuevo {
                    continue;
                }
                bloques.try_reserve(1).map_err(|_| Error::SinMemoria)?;
                bloques.insert(clave, Bloque::crear()?.pixeles);
            }
            let pixeles = bloques.get_mut(&clave).ok_or(Error::DatosInvalidos)?;
            pixeles[indice] = std::array::from_fn(|i| anterior[i] ^ nuevo[i]);
        }
        let mut lista = Vec::new();
        lista
            .try_reserve_exact(bloques.len())
            .map_err(|_| Error::SinMemoria)?;
        for (clave, pixeles) in bloques {
            let bytes = pixeles.as_flattened();
            if bytes.iter().all(|&b| b == 0) {
                continue;
            }
            let datos = match self.compresor.comprimir(bytes)? {
                Some(datos) if datos.len() < BYTES_BLOQUE => datos.into_boxed_slice(),
                Some(_) => return Err(Error::DatosInvalidos),
                None => Box::from(bytes),
            };

            lista.push(Diferencia { clave, datos });
        }
        if lista.is_empty() {
            return Ok(false);
        }
        lista.shrink_to_fit();
        let mut paso = Paso::Trazo(id, activa.id, lista);
        self.reservar(paso.memoria_bytes())?;
        Self::aplicar(&mut self.documento, &self.compresor, &mut paso, true)?;
        self.registrar(paso);
        Ok(true)
    }

    /// @brief Aplica un paso en sentido directo o inverso preparando los bloques antes de publicar.
    /// @param documento Documento objetivo.
    /// @param compresor Compresor para reconstruir diferencias comprimidas.
    /// @param paso Paso a ejecutar.
    /// @param avanzar `true` para aplicar/rehacer, `false` para deshacer.
    /// @return `Ok(())` o `Error` sin dejar cambios parciales.
    fn aplicar(
        documento: &mut Documento,
        compresor: &C,
        paso: &mut Paso,
        avanzar: bool,
    ) -> Result<(), Error> {
        match paso {
            Paso::Interpolar(lote) => lote.aplicar(documento, avanzar)?,
            Paso::Eliminar(alterno, ..) => documento.intercambiar(alterno),
            Paso::Insertar(i) => documento.aplicar_insercion(i, avanzar)?,
            Paso::Trasladar(t, _) => documento.aplicar_traslado(t, avanzar)?,
            Paso::Anexo(id, copia, activa, nueva_pista) => {
                if avanzar {
                    documento.anexar(*id, *copia, *activa, *nueva_pista)?
                } else {
                    documento.retirar_ultimo()
                }
            }
            Paso::Mover(id, desde, hasta) => {
                documento.mover(*id, if avanzar { *hasta } else { *desde })?
            }
            Paso::Tiempo(id, antes, despues) => {
                documento.marcas[id.indice()] = if avanzar { *despues } else { *antes }
            }
            Paso::Capas(id, edicion) => edicion.aplicar(documento.editar_capas(*id)?, avanzar)?,
            Paso::Trazo(id, id_capa, lista) => {
                let capas = documento.editar_capas(*id)?;
                let capa = capas
                    .lista()
                    .iter()
                    .find(|c| c.id == *id_capa)
                    .ok_or(Error::CapaInvalida)?;
                let capa = &capa.pixeles;
                let mut cambios = Vec::new();
                cambios
                    .try_reserve_exact(lista.len())
                    .map_err(|_| Error::SinMemoria)?;
                for diferencia in lista.iter() {
                    let mut bloque = Bloque::crear()?;
                    let bytes = bloque.pixeles.as_flattened_mut();
                    if diferencia.datos.len() == BYTES_BLOQUE {
                        bytes.copy_from_slice(&diferencia.datos)
                    } else {
                        compresor.descomprimir(&diferencia.datos, bytes)?
                    }
                    if let Some(base) = capa.bloques.get(&diferencia.clave) {
                        for (b, a) in bytes.iter_mut().zip(base.pixeles.as_flattened()) {
                            *b ^= *a;
                        }
                    }
                    cambios.push((
                        diferencia.clave,
                        bloque.actualizar_ocupacion().then(|| Arc::new(bloque)),
                    ));
                }
                capas.preparar_edicion(*id_capa, lista.len())?;
                let capa = capas.editar();

                for (clave, bloque) in cambios {
                    if let Some(bloque) = bloque {
                        capa.bloques.insert(clave, bloque);
                    } else {
                        capa.bloques.remove(&clave);
                    }
                }
            }
        }
        Ok(())
    }
    /// @brief Destino del siguiente paso para sincronizar el cabezal.
    pub fn destino_historial(&self, rehacer: bool) -> Option<IdFotograma> {
        let i = if rehacer {
            self.cursor
        } else {
            self.cursor.checked_sub(1)?
        };
        Some(match self.pasos.get(i)? {
            Paso::Interpolar(lote) => lote.inicio,
            Paso::Trasladar(t, _) => t.id,
            Paso::Insertar(i) => {
                if rehacer {
                    i.nuevo
                } else {
                    i.referencia
                }
            }
            Paso::Eliminar(_, antes, despues, _) => {
                if rehacer {
                    *despues
                } else {
                    *antes
                }
            }
            Paso::Mover(id, ..)
            | Paso::Trazo(id, ..)
            | Paso::Tiempo(id, ..)
            | Paso::Capas(id, _) => *id,
            Paso::Anexo(origen, copia, ..) => {
                if rehacer {
                    *copia
                } else {
                    *origen
                }
            }
        })
    }

    /// @brief Posición vacía que quedará seleccionada al deshacer su ocupación.
    pub fn hueco_al_deshacer(&self) -> Option<usize> {
        match self.pasos.get(self.cursor.checked_sub(1)?)? {
            Paso::Insertar(i) if i.hueco => usize::try_from(i.tiempo).ok(),
            _ => None,
        }
    }

    /// @brief Revierte el paso anterior al cursor.
    /// @return `Ok(true)` si deshizo, `Ok(false)` al alcanzar el paso más antiguo, o `Error`.
    pub fn deshacer(&mut self) -> Result<bool, Error> {
        let Some(indice) = self.cursor.checked_sub(1) else {
            return Ok(false);
        };
        Self::aplicar(
            &mut self.documento,
            &self.compresor,
            &mut self.pasos[indice],
            false,
        )?;
        self.cursor = indice;
        Ok(true)
    }

    /// @brief Reaplica el paso siguiente al cursor.
    /// @return `Ok(true)` si rehizo, `Ok(false)` si no hay pasos futuros, o `Error`.
    pub fn rehacer(&mut self) -> Result<bool, Error> {
        let Some(paso) = self.pasos.get_mut(self.cursor) else {
            return Ok(false);
        };
        Self::aplicar(&mut self.documento, &self.compresor, paso, true)?;
        self.cursor += 1;
        Ok(true)
    }
}
