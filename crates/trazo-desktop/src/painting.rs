//! @file painting.rs
//! @brief Entrada, pintura interactiva y vista previa del lienzo.

mod editing;
mod motion;
mod timeline;
mod tween;
mod warp;

use egui::{
    Color32, ColorImage, Event, Key, PointerButton, Pos2, Rect, TextureHandle, TextureOptions,
    TouchDeviceId, TouchId, TouchPhase,
};
use trazo_core::{
    AccionCapa, Animacion, Capa, Capas, Dimensiones, Documento, Editor, Error, Exposicion,
    IdCarpeta, IdFotograma, LADO_BLOQUE_PX, MAX_CAPAS, ModoMezcla, Muestra, Pixel, PuntaPincel,
    Trazo,
};
use trazo_io::Lz4;
use trazo_render::{MotorCpu, superponer_pixel};

use editing::{Edicion, Util};

use crate::icons::{self, iconos};

const ANCHO: u16 = 512;
const ALTO: u16 = 320;
pub(crate) const TAMANO: [usize; 2] = [ANCHO as usize, ALTO as usize];
const CURVA_PREDETERMINADA: [u8; 4] = [0, 100, 100, 0];
const MAX_MUESTRAS: usize = 8192;
const HISTORIAL_BYTES: usize = 16 * 1024 * 1024;

/// @brief Dispositivo que originó un gesto de dibujo o edición.
#[derive(PartialEq, Clone, Copy)]
enum Origen {
    Raton,
    Contacto(TouchDeviceId, TouchId),
}

#[derive(Clone, Copy, PartialEq)]
enum Presion {
    Dispositivo,
    Fija,
    Simulada,
}

/// @brief Última muestra de entrada aceptada durante un trazo.
#[derive(Clone, Copy, Debug, PartialEq)]
enum EntradaPincel {
    Raton,
    Contacto(Option<f32>),
}

/// @brief Rectángulo inclusivo de píxeles modificados en el lienzo.
#[derive(Copy, Clone)]
struct Region {
    izquierda: usize,
    derecha: usize,
    arriba: usize,
    abajo: usize,
}

#[derive(Clone, Copy)]
struct PresionPincel {
    tamano: bool,
    opacidad: bool,
    minimo_tamano: u8,
    minimo_opacidad: u8,
    intensidad: u8,
    flujo: u8,
    espaciado: u8,
}

impl Default for PresionPincel {
    fn default() -> Self {
        Self {
            tamano: true,
            opacidad: false,
            minimo_tamano: 0,
            minimo_opacidad: 0,
            intensidad: 100,
            flujo: 100,
            espaciado: 25,
        }
    }
}

/// @brief Estado transitorio de un trazo en curso antes de confirmarlo en el historial.
struct Gesto {
    origen: Origen,
    trazo: Trazo,
    inicio: (u32, u32),
    color: Pixel,
    difuminar: bool,
    radio: u16,
    ajustes_presion: PresionPincel,
    cobertura: Vec<u8>,
    ultimo_sello: Option<(u32, u32, u32, u8)>,
    region: Option<Region>,
    presion: f32,
    respuesta: f32,
    filtrado: Option<[f32; 2]>,
    puntos: Vec<Option<(u32, u32)>>,
}

/// @brief Controlador de pintura interactiva, vista previa en textura y paneles de herramientas.
pub(crate) struct Pintura {
    editor: Editor<Lz4>,
    pub(super) guardada: Option<Animacion>,
    actual: IdFotograma,
    tiempo: timeline::Tiempo,
    dimensiones: Dimensiones,
    previa: Vec<Pixel>,
    textura: TextureHandle,
    gesto: Option<Gesto>,
    entrada_pincel: Option<EntradaPincel>,
    malla: warp::Controles,
    movimiento: motion::Controles,
    interpolacion: tween::Ajustes,
    pendiente: Option<Region>,
    color: [u8; 3],
    radio: u16,
    punta: Option<PuntaPincel>,
    repetir_punta: bool,
    ajustes_presion: PresionPincel,
    modo: Presion,
    estabilizador: u8,
    curva_presion: [u8; 4],
    edicion: Edicion,
    aviso: Option<Error>,
}

/// @brief Expande una región sucia para incluir el tramo horizontal `[a, b]` en `fila`.
/// @param region Región acumulada a expandir in situ.
/// @param fila Índice de fila en píxeles.
/// @param a Columna inicial inclusiva.
/// @param b Columna final inclusiva.
fn incluir(region: &mut Option<Region>, fila: usize, a: usize, b: usize) {
    let r = region.get_or_insert(Region {
        izquierda: a,
        derecha: b,
        arriba: fila,
        abajo: fila,
    });
    r.izquierda = r.izquierda.min(a);
    r.derecha = r.derecha.max(b);
    r.arriba = r.arriba.min(fila);
    r.abajo = r.abajo.max(fila);
}

/// @brief Acota los píxeles distintos entre dos capas sin materializar el lienzo.
fn acotar_diferencias(a: &Capa, b: &Capa, region: &mut Option<Region>) {
    const LADO: usize = LADO_BLOQUE_PX as usize;
    const COLUMNAS: usize = TAMANO[0].div_ceil(LADO);
    const FILAS: usize = TAMANO[1].div_ceil(LADO);
    const VACIA: [Pixel; LADO] = [[0; 4]; LADO];

    fn indexar(capa: &Capa) -> [Option<&[Pixel]>; COLUMNAS * FILAS] {
        let mut bloques = [None; COLUMNAS * FILAS];
        for ((x, y), pixeles) in capa.bloques() {
            bloques[y as usize * COLUMNAS + x as usize] = Some(pixeles);
        }
        bloques
    }
    for (i, (a, b)) in indexar(a).into_iter().zip(indexar(b)).enumerate() {
        match (a, b) {
            (None, None) => continue,
            (Some(a), Some(b)) if std::ptr::eq(a, b) => continue,
            _ => {}
        }
        let x = i % COLUMNAS * LADO;
        let y = i / COLUMNAS * LADO;
        let ancho = LADO.min(TAMANO[0] - x);
        for fila in 0..LADO.min(TAMANO[1] - y) {
            let inicio = fila * LADO;
            let a = a.map_or(&VACIA[..ancho], |p| &p[inicio..inicio + ancho]);
            let b = b.map_or(&VACIA[..ancho], |p| &p[inicio..inicio + ancho]);
            if a != b {
                let mut antes = a.iter().zip(b);
                if let (Some(izquierda), Some(derecha)) = (
                    antes.clone().position(|(a, b)| a != b),
                    antes.rposition(|(a, b)| a != b),
                ) {
                    incluir(region, y + fila, x + izquierda, x + derecha);
                }
            }
        }
    }
}

/// @brief Convierte una posición de pantalla dentro de `area` a coordenadas de píxel del lienzo.
/// @param area Rectángulo del lienzo en coordenadas de `egui`.
/// @param pos Posición del puntero.
/// @return `Some((x, y))` dentro del lienzo o `None` si está fuera o no es finita.
fn localizar(area: Rect, pos: Pos2) -> Option<(u32, u32)> {
    let punto = (pos - area.min) / area.size();
    if !(0.0..1.0).contains(&punto.x) || !(0.0..1.0).contains(&punto.y) {
        return None;
    }
    Some((
        (punto.x * f32::from(ANCHO)) as u32,
        (punto.y * f32::from(ALTO)) as u32,
    ))
}

/// @brief Aplica el filtro del HTML a las coordenadas, sin modificar la presión.
fn estabilizar(
    anterior: &mut Option<[f32; 2]>,
    punto: Option<(u32, u32)>,
    respuesta: f32,
) -> Option<(u32, u32)> {
    let Some((x, y)) = punto else {
        *anterior = None;
        return None;
    };
    let [x, y] = [x as f32, y as f32];
    let filtrado = anterior.get_or_insert([x, y]);
    filtrado[0] += (x - filtrado[0]) * respuesta;
    filtrado[1] += (y - filtrado[1]) * respuesta;
    Some((filtrado[0].round() as u32, filtrado[1].round() as u32))
}

/// @brief Interpola los cuatro controles de presión equiespaciados del HTML.
fn presion_simulada(curva: [u8; 4], t: f64) -> f32 {
    let tramo = t.clamp(0., 1.) * 3.;
    let i = (tramo as usize).min(2);
    let f = tramo - i as f64;
    ((f64::from(curva[i]) * (1. - f) + f64::from(curva[i + 1]) * f) / 100.) as f32
}

impl Pintura {
    /// @brief Crea el estado de pintura con un documento vacío de `512 × 320` y su textura.
    /// @param contexto Contexto `egui` donde registrar la textura del lienzo.
    /// @return `Pintura` inicializada o `Error`.
    pub(crate) fn crear(contexto: &egui::Context) -> Result<Self, Error> {
        icons::registrar(contexto);
        let dimensiones = Dimensiones::crear(u32::from(ANCHO), u32::from(ALTO))?;
        let imagen = ColorImage::new([1, 1], vec![Color32::TRANSPARENT]);
        let documento = Documento::crear(dimensiones);
        Ok(Self {
            actual: documento.primero(),
            tiempo: timeline::Tiempo::default(),
            guardada: Some(Capas::inicial(Capa::crear(dimensiones)).into()),
            editor: Editor::crear(documento, Lz4, HISTORIAL_BYTES),
            dimensiones,
            previa: Vec::new(),
            textura: contexto.load_texture("paint", imagen, TextureOptions::NEAREST),
            gesto: None,
            entrada_pincel: None,
            malla: warp::Controles::default(),
            movimiento: motion::Controles::default(),
            interpolacion: tween::Ajustes::default(),
            pendiente: None,
            color: [28, 35, 54],
            radio: 6,
            punta: None,
            repetir_punta: false,
            ajustes_presion: PresionPincel::default(),
            modo: Presion::Dispositivo,
            estabilizador: 0,
            curva_presion: CURVA_PREDETERMINADA,
            edicion: Edicion::default(),
            aviso: None,
        })
    }

    /// @brief Selecciona una punta para los trazos siguientes.
    pub(super) fn cargar_punta(&mut self, punta: PuntaPincel) {
        self.punta = Some(punta);
        self.repetir_punta = false;
    }

    /// @brief Inserta una capa raster y actualiza el lienzo.
    pub(super) fn importar_capa(&mut self, capa: trazo_core::Capa) -> Result<(), Error> {
        self.editor
            .cambiar_capa(self.actual, AccionCapa::Importar(capa))?;
        self.restaurar()
    }

    /// @brief Devuelve el tiempo que se exportará en una imagen estática.
    pub(super) fn posicion_exportacion(&self) -> usize {
        self.tiempo.posicion
    }

    /// @brief Indica si hay un trazo activo o diferencias respecto a la última versión guardada.
    /// @return `true` si existen cambios sin guardar.
    pub(crate) fn tiene_cambios(&self) -> bool {
        self.gesto.is_some()
            || self.malla.arrastre.is_some()
            || self
                .guardada
                .as_ref()
                .is_none_or(|base| !self.editor.documento().coincide(base, self.tiempo.fps))
    }

    /// @brief Devuelve la colección de capas del fotograma actual.
    /// @return Referencia a `Capas` o `Error`.
    pub(super) fn capas(&self) -> Result<&Capas, Error> {
        let documento = self.editor.documento();
        documento.capas(self.actual)
    }

    /// @brief Indica si hay un trazo o gesto de herramienta en curso.
    /// @return `true` mientras dure un gesto activo.
    pub(super) fn en_trazo(&self) -> bool {
        self.gesto.is_some() || self.edicion.origen.is_some() || self.malla.arrastre.is_some()
    }

    /// @brief Reemplaza el documento activo con capas cargadas e inicia un historial limpio.
    /// @param capa Capas validadas con dimensiones iguales al lienzo.
    /// @param recuperada `true` si proviene de respaldo (conserva el indicador sin guardar).
    /// @return `Ok(())` o `Error::DimensionInvalida`.
    pub(super) fn cargar(&mut self, capa: Animacion, recuperada: bool) -> Result<(), Error> {
        if capa.dimensiones() != self.dimensiones {
            return Err(Error::DimensionInvalida);
        }
        let documento = Documento::desde_animacion(&capa);
        documento.obtener_capa(documento.primero())?;
        self.previa = Vec::new();
        self.actual = documento.primero();
        self.tiempo = timeline::Tiempo::default();
        self.tiempo.fps = capa.fps();
        self.editor = Editor::crear(documento, Lz4, HISTORIAL_BYTES);
        self.guardada = (!recuperada).then_some(capa);
        self.gesto = None;
        self.edicion = Edicion::default();
        self.malla = warp::Controles::default();
        self.movimiento = motion::Controles::default();
        self.interpolacion = tween::Ajustes::default();
        self.aviso = None;
        self.invalidar();
        Ok(())
    }

    /// @brief Materializa la capa activa únicamente para una operación que necesita píxeles densos.
    fn raster_activo(&self) -> Result<Vec<Pixel>, Error> {
        let capa = self.editor.documento().obtener_capa(self.actual)?;
        let cantidad = TAMANO[0] * TAMANO[1];
        let mut datos = Vec::new();
        datos
            .try_reserve_exact(cantidad)
            .map_err(|_| Error::SinMemoria)?;
        datos.resize(cantidad, [0; 4]);
        capa.recorrer_segmentos(|inicio, tramo| {
            datos[inicio..inicio + tramo.len()].copy_from_slice(tramo);
        })?;
        Ok(datos)
    }

    /// @brief Descarta la vista previa y vuelve a la capa activa confirmada.
    /// @return `Ok(())` o `Error` de composición.
    fn restaurar(&mut self) -> Result<(), Error> {
        let documento = self.editor.documento();
        self.tiempo.posicion = documento.posicion(self.actual)?;
        self.tiempo.vacio = false;
        self.tiempo.invalidar(self.actual);
        self.sincronizar();
        Ok(())
    }

    fn sincronizar(&mut self) {
        self.malla.seleccion.clear();
        self.interpolacion.confirmar = false;
        self.previa = Vec::new();
        self.invalidar();
    }

    /// @brief Acota el cambio entre instantes en todos los canales raster visibles.
    fn region_al_navegar(&self, destino: usize) -> Option<Option<Region>> {
        let doc = self.editor.documento();
        if self.pendiente.is_some()
            || !self.previa.is_empty()
            || self.tiempo.cebolla
            || self.textura.resolution() != TAMANO
            || doc.capas_en_movimiento().next().is_some()
        {
            return None;
        }
        let vacia = Capa::crear(self.dimensiones);
        let mut region = None;
        for canal in (0..doc.pistas()).filter(|&canal| doc.visible(canal)) {
            let anterior = doc.en_tiempo(canal, self.tiempo.posicion);
            let siguiente = doc.en_tiempo(canal, destino);
            if anterior == siguiente {
                continue;
            }
            let antes = match anterior {
                Some(id) => doc.capas(id).ok()?.lista(),
                None => &[],
            };
            let despues = match siguiente {
                Some(id) => doc.capas(id).ok()?.lista(),
                None => &[],
            };
            if antes.iter().chain(despues).any(|c| !c.es_basica()) {
                return None;
            }
            if antes.is_empty() || despues.is_empty() {
                for capa in antes
                    .iter()
                    .chain(despues)
                    .filter(|c| c.visible && c.opacidad > 0)
                {
                    acotar_diferencias(&vacia, &capa.pixeles, &mut region);
                }
            } else {
                if antes.len() != despues.len() {
                    return None;
                }
                for (a, b) in antes.iter().zip(despues) {
                    if a.id != b.id || a.visible != b.visible || a.opacidad != b.opacidad {
                        return None;
                    }
                    if a.visible && a.opacidad > 0 {
                        acotar_diferencias(&a.pixeles, &b.pixeles, &mut region);
                    }
                }
            }
        }
        Some(region)
    }

    /// @brief Marca el lienzo completo como pendiente de subida parcial a GPU.
    fn invalidar(&mut self) {
        self.pendiente = Some(Region {
            izquierda: 0,
            derecha: TAMANO[0] - 1,
            arriba: 0,
            abajo: TAMANO[1] - 1,
        });
    }

    /// @brief Cancela cualquier gesto en curso y restaura la vista previa sin confirmar cambios.
    pub(crate) fn cancelar(&mut self) {
        self.edicion.cancelar();
        if self.gesto.take().is_some() || self.malla.arrastre.take().is_some() {
            self.aviso = self.restaurar().err();
        }
    }

    /// @brief Ejecuta deshacer o rehacer fuera de un trazo y actualiza la vista previa.
    /// @param rehacer `true` para rehacer, `false` para deshacer.
    fn historial(&mut self, rehacer: bool) {
        if self.en_trazo() {
            return;
        }
        let destino = self.editor.destino_historial(rehacer);
        let hueco = if rehacer {
            None
        } else {
            self.editor.hueco_al_deshacer()
        };
        let cambio = if rehacer {
            self.editor.rehacer()
        } else {
            self.editor.deshacer()
        };
        self.aviso = match cambio {
            Ok(true) => {
                self.tiempo.limpiar();
                if let Some(id) = destino {
                    self.actual = id;
                }
                self.restaurar()
                    .and_then(|()| {
                        if let Some(t) = hueco {
                            self.navegar(t)?;
                        }
                        Ok(())
                    })
                    .err()
            }
            Ok(false) => None,
            Err(error) => Some(error),
        };
    }

    /// @brief Confirma la región pintada del gesto activo como un único paso de historial.
    /// @return `Ok(())` o `Error` tras restaurar la vista previa.
    fn confirmar(&mut self) -> Result<(), Error> {
        let previa = std::mem::take(&mut self.previa);
        let Some(r) = self.gesto.take().and_then(|g| g.region) else {
            return Ok(());
        };
        let filas = previa.as_chunks::<{ TAMANO[0] }>().0;
        let muestras = (0u32..)
            .zip(filas)
            .take(r.abajo + 1)
            .skip(r.arriba)
            .flat_map(|(y, fila)| {
                (0u32..)
                    .zip(fila)
                    .take(r.derecha + 1)
                    .skip(r.izquierda)
                    .map(move |(x, &pixel)| (x, y, pixel))
            });
        let id = self.actual;
        self.tiempo.invalidar(id);
        if let Err(error) = self.editor.trazar(id, muestras) {
            self.restaurar()?;
            return Err(error);
        }
        Ok(())
    }

    fn sellar(
        &mut self,
        punto: Option<(u32, u32)>,
        fuerza: f32,
        terminar: bool,
    ) -> Result<(), Error> {
        let gesto = self.gesto.as_mut().ok_or(Error::DatosInvalidos)?;
        let Some((x, y)) = punto.filter(|_| fuerza > 0.) else {
            gesto.trazo.interrumpir();
            gesto.ultimo_sello = None;
            return Ok(());
        };
        let ajustes = gesto.ajustes_presion;
        let factor = |activo, minimo| {
            if activo {
                let minimo = f32::from(minimo) / 100.;
                minimo + (1. - minimo) * fuerza
            } else {
                1.
            }
        };
        let radio_px =
            (factor(ajustes.tamano, ajustes.minimo_tamano) * f32::from(gesto.radio)).ceil() as u32;
        let alfa = (factor(ajustes.opacidad, ajustes.minimo_opacidad)
            * 255.
            * (f32::from(ajustes.flujo) / 100.))
            .round() as u8;
        let original = self.editor.documento().obtener_capa(self.actual)?;
        let usa_cobertura = !gesto.cobertura.is_empty();
        let punta = self.punta.as_ref().filter(|_| !gesto.difuminar);
        let repetir = self.repetir_punta;
        let sello = (x, y, radio_px, alfa);
        if !terminar && usa_cobertura && gesto.ultimo_sello == Some(sello) {
            return Ok(());
        }
        gesto.ultimo_sello = Some(sello);
        let mut resultado = Ok(());
        gesto.trazo.agregar_tramos(
            Muestra { x, y, radio_px },
            punta.is_some() && !repetir,
            terminar,
            |sello, fila, a, b| {
                let inicio = fila * TAMANO[0];
                let tramo = &mut self.previa[inicio + a..=inicio + b];
                if !usa_cobertura && self.edicion.mascara.is_none() {
                    tramo.fill(gesto.color);
                } else {
                    for (i, pixel) in tramo.iter_mut().enumerate() {
                        let x = a + i;
                        let punto = (x as u32, fila as u32);
                        if self
                            .edicion
                            .mascara
                            .as_ref()
                            .is_some_and(|m| !m.contiene(punto))
                        {
                            continue;
                        }
                        if !usa_cobertura {
                            *pixel = gesto.color;
                            continue;
                        }
                        let alfa = punta.as_ref().map_or(alfa, |punta| {
                            ((u16::from(alfa)
                                * u16::from(if repetir {
                                    punta.patron(x, fila)
                                } else {
                                    punta.alfa(sello, x, fila)
                                })
                                + 127)
                                / 255) as u8
                        });
                        if alfa == 0 {
                            continue;
                        }
                        let cobertura = &mut gesto.cobertura[inicio + x];
                        let acumulada = 255
                            - ((u16::from(255 - *cobertura) * u16::from(255 - alfa) + 127) / 255)
                                as u8;
                        if acumulada == *cobertura {
                            continue;
                        }
                        *cobertura = acumulada;
                        let efectivo = ((u16::from(acumulada) * u16::from(ajustes.intensidad) + 50)
                            / 100) as u8;
                        let base = if gesto.difuminar {
                            original.difuminar_pixel(punto.0, punto.1, efectivo)
                        } else {
                            original.leer_pixel(punto.0, punto.1)
                        };
                        let base = match base {
                            Ok(base) => base,
                            Err(error) => {
                                resultado = Err(error);
                                return;
                            }
                        };
                        if gesto.difuminar {
                            *pixel = base;
                        } else if gesto.color[3] == 0 {
                            let alfa = ((u16::from(base[3]) * u16::from(255 - efectivo) + 127)
                                / 255) as u8;
                            *pixel = if alfa == 0 {
                                [0; 4]
                            } else {
                                [base[0], base[1], base[2], alfa]
                            };
                        } else {
                            *pixel = superponer_pixel(
                                base,
                                [gesto.color[0], gesto.color[1], gesto.color[2], efectivo],
                            );
                        }
                    }
                }
                incluir(&mut gesto.region, fila, a, b);
                incluir(&mut self.pendiente, fila, a, b);
            },
        )?;
        resultado
    }

    /// @brief Recorre cada segmento por longitud de arco con la curva de presión por tramos.
    fn afinar(&mut self) -> Result<(), Error> {
        let gesto = self.gesto.as_mut().ok_or(Error::DatosInvalidos)?;
        let puntos = std::mem::take(&mut gesto.puntos);
        let distancia = |par: &[Option<(u32, u32)>]| match par {
            [Some((x, y)), Some((u, v))] => {
                f64::from(x.abs_diff(*u)).hypot(f64::from(y.abs_diff(*v)))
            }
            _ => 0.,
        };
        let longitud: f64 = puntos.windows(2).map(distancia).sum();
        if longitud <= 1. {
            return Ok(());
        }
        gesto.trazo.interrumpir();
        gesto.ultimo_sello = None;
        gesto.cobertura.fill(0);
        self.pendiente = gesto.region;
        self.previa.fill([0; 4]);
        self.editor
            .documento()
            .obtener_capa(self.actual)?
            .recorrer_segmentos(|i, datos| {
                self.previa[i..i + datos.len()].copy_from_slice(datos)
            })?;
        let mut recorrido = 0.;
        let curva = self.curva_presion;
        for tramo in puntos.split(Option::is_none) {
            self.sellar(None, 0., false)?;
            if let [Some(p)] = tramo {
                self.sellar(Some(*p), 1., true)?;
            }
            for (indice, par) in tramo.windows(2).enumerate() {
                let [Some((x, y)), Some((u, v))] = par else {
                    continue;
                };
                let largo = distancia(par);
                let pasos = x.abs_diff(*u).max(y.abs_diff(*v));
                // Muestreo a un píxel solo en las puntas. El centro usa el interpolador normal.
                let pasos = if curva[1] == curva[2]
                    && recorrido >= longitud / 3.
                    && recorrido + largo <= longitud * 2. / 3.
                {
                    1
                } else {
                    pasos
                };
                for i in 0..=pasos {
                    let t = (recorrido + largo * f64::from(i) / f64::from(pasos)) / longitud;
                    let fuerza = presion_simulada(curva, t);
                    let coord = |a: u32, b: u32| (a * (pasos - i) + b * i + pasos / 2) / pasos;
                    self.sellar(
                        Some((coord(*x, *u), coord(*y, *v))),
                        fuerza,
                        i == pasos && indice + 2 == tramo.len(),
                    )?;
                }
                recorrido += largo;
            }
        }
        Ok(())
    }

    /// @brief Procesa una muestra de ratón o contacto para pincel, borrador o herramientas.
    /// @param area Rectángulo del lienzo en pantalla.
    /// @param origen Dispositivo emisor del evento.
    /// @param fase Fase táctil/puntero (`Start`, `Move`, `End`, `Cancel`).
    /// @param pos Posición en pantalla.
    /// @param presion Presión normalizada en `[0.0, 1.0]` cuando el dispositivo la reporta.
    /// @return `Ok(())` o `Error` de dominio.
    fn procesar(
        &mut self,
        area: Rect,
        origen: Origen,
        fase: TouchPhase,
        pos: Pos2,
        presion: Option<f32>,
    ) -> Result<(), Error> {
        if let Some(pose) = self.capas()?.activa().deformacion.clone() {
            return self.mover_nodos(area, origen, fase, pos, pose);
        }
        let punto = localizar(area, pos);
        if !matches!(
            self.edicion.util,
            Util::Pincel | Util::Borrador | Util::Difuminar
        ) {
            return self.editar(origen, fase, punto);
        }
        if fase == TouchPhase::Start
            && self.gesto.is_none()
            && let Some(inicio) = punto
        {
            if self.capas()?.activa().movimiento.is_some()
                || self.capas()?.activa().bloqueada
                || !self.capas()?.activa().visible
                || !self
                    .capas()?
                    .activa()
                    .activa_en_fotograma(self.tiempo.posicion as u32)
            {
                return Err(Error::CapaInvalida);
            }
            let ajustes_presion = self.ajustes_presion;
            let difuminar = self.edicion.util == Util::Difuminar;
            let mut cobertura = Vec::new();
            if difuminar
                || self.punta.is_some()
                || ajustes_presion.opacidad
                || ajustes_presion.intensidad < 100
                || ajustes_presion.flujo < 100
            {
                let total = TAMANO[0] * TAMANO[1];
                cobertura
                    .try_reserve_exact(total)
                    .map_err(|_| Error::SinMemoria)?;
                cobertura.resize(total, 0);
            }
            self.previa = self.raster_activo()?;
            let [r, g, b] = self.color;
            self.gesto = Some(Gesto {
                origen,
                inicio,
                trazo: Trazo::crear(self.dimensiones).con_espaciado(ajustes_presion.espaciado),
                difuminar,
                color: if self.edicion.util == Util::Borrador {
                    [0; 4]
                } else {
                    [r, g, b, 255]
                },
                radio: self.radio,
                ajustes_presion,
                cobertura,
                ultimo_sello: None,
                region: None,
                presion: 1.,
                respuesta: (1. - (f32::from(self.estabilizador) / 100.).powf(0.62) * 0.94)
                    .max(0.012),
                filtrado: None,
                puntos: Vec::new(),
            });
            self.aviso = None;
        }
        let Some(gesto) = self.gesto.as_mut().filter(|g| g.origen == origen) else {
            return Ok(());
        };
        if fase == TouchPhase::Cancel {
            self.cancelar();
            return Ok(());
        }
        if matches!(fase, TouchPhase::Start | TouchPhase::Move) {
            self.entrada_pincel = Some(match origen {
                Origen::Raton => EntradaPincel::Raton,
                Origen::Contacto(..) => {
                    EntradaPincel::Contacto(presion.filter(|p| (0.0..=1.0).contains(p)))
                }
            });
        }
        let fuerza = if self.modo == Presion::Dispositivo {
            presion.unwrap_or(gesto.presion)
        } else {
            1.
        };
        if !(0.0..=1.).contains(&fuerza) {
            self.cancelar();
            return Ok(());
        }
        gesto.presion = fuerza;
        let punto = if gesto.respuesta == 1. || fase == TouchPhase::End || fuerza == 0. {
            gesto.filtrado = None;
            punto
        } else {
            estabilizar(&mut gesto.filtrado, punto, gesto.respuesta)
        };
        let punto = match self.edicion.regla {
            Some(regla) => punto.and_then(|p| regla.proyectar(gesto.inicio, p, self.dimensiones)),
            None => punto,
        };
        if self.modo == Presion::Simulada && gesto.puntos.last() != Some(&punto) {
            if gesto.puntos.len() == MAX_MUESTRAS {
                return Err(Error::SinMemoria);
            }
            gesto.puntos.try_reserve(1).map_err(|_| Error::SinMemoria)?;
            gesto.puntos.push(punto);
        }
        self.sellar(punto, fuerza, fase == TouchPhase::End)?;
        if fase == TouchPhase::End && self.modo == Presion::Simulada {
            self.afinar()?;
        }
        if fase == TouchPhase::End {
            self.confirmar()?
        }
        Ok(())
    }

    /// @brief Procesa los eventos `egui` del cuadro: puntero, tacto, atajos y portapapeles.
    /// @param area Rectángulo del lienzo en pantalla.
    /// @param eventos Lista ordenada de eventos del cuadro.
    /// @return `Ok(())` o `Error` de dominio.
    #[cfg(test)]
    fn eventos(&mut self, area: Rect, eventos: &[Event]) -> Result<(), Error> {
        self.recibir(area, area, eventos)
    }

    fn recibir(&mut self, area: Rect, visible: Rect, eventos: &[Event]) -> Result<(), Error> {
        // egui-winit emite el contacto y después su puntero sintético.
        let mut emulado = None;
        for evento in eventos {
            match *evento {
                Event::Touch {
                    device_id,
                    id,
                    phase,
                    pos,
                    force,
                } => {
                    emulado = Some(pos);
                    if phase == TouchPhase::Start && !visible.contains(pos) {
                        continue;
                    }
                    self.procesar(area, Origen::Contacto(device_id, id), phase, pos, force)?;
                }
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    ..
                } if emulado.take() != Some(pos) && (!pressed || visible.contains(pos)) => self
                    .procesar(
                        area,
                        Origen::Raton,
                        if pressed {
                            TouchPhase::Start
                        } else {
                            TouchPhase::End
                        },
                        pos,
                        None,
                    )?,
                Event::PointerMoved(pos) if emulado != Some(pos) => {
                    self.procesar(area, Origen::Raton, TouchPhase::Move, pos, None)?
                }
                Event::PointerGone if emulado.take().is_none() => self.cancelar(),
                Event::WindowFocused(false)
                | Event::Key {
                    key: Key::Escape,
                    pressed: true,
                    ..
                } => self.cancelar(),
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if modifiers.command => match key {
                    Key::D if !self.en_trazo() => self.edicion.deseleccionar(),
                    Key::Z => self.historial(modifiers.shift),
                    Key::Y => self.historial(true),
                    _ => {}
                },
                Event::Key {
                    key: tecla,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                    ..
                } if !self.en_trazo() => {
                    self.edicion.util = match tecla {
                        Key::B => Util::Pincel,
                        Key::V => Util::Mover,
                        Key::E => Util::Borrador,
                        Key::M => Util::Rectangulo,
                        Key::L => Util::Lazo,
                        Key::G => Util::Relleno,
                        Key::I => Util::Gotero,
                        _ => continue,
                    }
                }
                Event::Copy if !self.en_trazo() => self.copiar(false)?,
                Event::Cut if !self.en_trazo() => self.copiar(true)?,
                Event::Paste(_) if !self.en_trazo() => self.pegar(None)?,
                _ => {}
            }
        }
        Ok(())
    }

    /// @brief Sustituye la textura por un texel transparente de 1×1.
    fn subir_vacia(&mut self) {
        if self.textura.resolution() != [1, 1] {
            self.textura.set(
                ColorImage::new([1, 1], vec![Color32::TRANSPARENT]),
                TextureOptions::NEAREST,
            );
        }
    }

    /// @brief Sustituye la textura del lienzo. La transparencia uniforme usa un texel.
    fn subir_completa(&mut self, datos: &[Pixel]) {
        if datos.iter().all(|p| *p == [0; 4]) {
            self.subir_vacia();
        } else {
            self.textura.set(
                ColorImage::from_rgba_unmultiplied(TAMANO, datos.as_flattened()),
                TextureOptions::NEAREST,
            );
        }
    }

    /// @brief Indica si el instante visible carece de bloques pintados en todas las pistas.
    fn instante_vacio(&self) -> bool {
        let doc = self.editor.documento();
        let t = self.tiempo.posicion;
        if doc.capas_en_movimiento().any(|(canal, c)| {
            doc.visible(canal) && c.activa_en_fotograma(t as u32) && c.pixeles.contar_bloques() != 0
        }) {
            return false;
        }
        (0..doc.pistas()).filter(|&p| doc.visible(p)).all(|p| {
            doc.en_tiempo(p, t)
                .and_then(|id| doc.capas(id).ok())
                .is_none_or(|capas| {
                    capas
                        .lista()
                        .iter()
                        .filter(|c| c.visible && c.opacidad > 0 && c.activa_en_fotograma(t as u32))
                        .all(|c| c.pixeles.contar_bloques() == 0)
                })
        })
    }

    /// @brief Recompone la región pendiente y actualiza la textura de presentación.
    fn actualizar(&mut self) {
        let Some(r) = self.pendiente.take() else {
            return;
        };
        if self.usar_malla_gpu() {
            if self
                .editor
                .documento()
                .obtener_capa(self.actual)
                .is_ok_and(|c| c.contar_bloques() == 0)
            {
                self.subir_vacia();
                return;
            }
            match self.raster_activo() {
                Ok(datos) => self.subir_completa(&datos),
                Err(error) => {
                    self.pendiente = Some(r);
                    self.aviso = Some(error);
                }
            }
            return;
        }
        if !self.tiempo.cebolla && self.previa.is_empty() && self.instante_vacio() {
            self.subir_vacia();
            return;
        }
        let (origen, tamano) = if self.textura.resolution() == TAMANO {
            (
                [r.izquierda, r.arriba],
                [r.derecha - r.izquierda + 1, r.abajo - r.arriba + 1],
            )
        } else {
            ([0, 0], TAMANO)
        };
        let datos = match MotorCpu.presentar_tiempo(
            self.editor.documento(),
            self.tiempo.posicion,
            (!self.previa.is_empty()).then_some((self.actual, self.previa.as_slice())),
            origen,
            tamano,
            if self.tiempo.cebolla {
                self.tiempo.alcance_cebolla
            } else {
                Default::default()
            },
        ) {
            Ok(datos) => datos,
            Err(error) => {
                self.pendiente = Some(r);
                self.aviso = Some(error);
                return;
            }
        };
        if tamano == TAMANO {
            self.subir_completa(&datos);
        } else {
            self.textura.set_partial(
                origen,
                ColorImage::from_rgba_unmultiplied(tamano, datos.as_flattened()),
                TextureOptions::NEAREST,
            );
        }
    }

    /// @brief Dibuja el panel de capas, botones de orden/opacidad y lista de selección.
    /// @param ui Contexto `egui`.
    pub(super) fn panel_capas(&mut self, ui: &mut egui::Ui) {
        let Ok(capas) = self.capas() else { return };
        let activa = capas.activa();
        let lista = capas.lista();
        let mut seleccion = None;
        let mut cambio = None;
        ui.heading("Capas");
        ui.horizontal_wrapped(|ui| {
            for (nombre, accion, permitida) in [
                ("Nueva", AccionCapa::Crear, lista.len() < MAX_CAPAS),
                ("Duplicar", AccionCapa::Duplicar, lista.len() < MAX_CAPAS),
                ("Eliminar", AccionCapa::Eliminar, lista.len() > 1),
                (
                    "Subir",
                    AccionCapa::Subir,
                    lista.last().is_some_and(|c| c.id != activa.id),
                ),
                (
                    "Bajar",
                    AccionCapa::Bajar,
                    lista.first().is_some_and(|c| c.id != activa.id),
                ),
                (
                    if activa.visible { "Ocultar" } else { "Mostrar" },
                    AccionCapa::AlternarVisibilidad,
                    true,
                ),
                (
                    if activa.bloqueada {
                        "Desbloquear"
                    } else {
                        "Bloquear"
                    },
                    AccionCapa::AlternarBloqueo,
                    true,
                ),
            ] {
                if ui
                    .add_enabled(permitida, egui::Button::new(nombre))
                    .clicked()
                {
                    cambio = Some(accion);
                }
            }
        });
        ui.horizontal(|ui| {
            let porcentaje = (u16::from(activa.opacidad) * 100 + 127) / 255;
            ui.label(format!("Opacidad {porcentaje}%"));
            for (texto, valor) in [
                ("-", porcentaje.saturating_sub(10)),
                ("+", (porcentaje + 10).min(100)),
            ] {
                if ui.button(texto).clicked()
                    && let Ok(opacidad) = u8::try_from((valor * 255 + 50) / 100)
                {
                    cambio = Some(AccionCapa::CambiarOpacidad(opacidad));
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("modo_mezcla")
                .selected_text(activa.modo.nombre())
                .width(115.)
                .show_ui(ui, |ui| {
                    for modo in ModoMezcla::TODOS {
                        if ui
                            .selectable_label(activa.modo == modo, modo.nombre())
                            .clicked()
                        {
                            cambio = Some(AccionCapa::CambiarModo(modo));
                        }
                    }
                });
            if ui
                .add(
                    egui::Button::new(format!(
                        "{} Recortar",
                        iconos::regular::ARROW_ELBOW_DOWN_RIGHT
                    ))
                    .selected(activa.recortar),
                )
                .clicked()
            {
                cambio = Some(AccionCapa::AlternarRecorte);
            }
            if activa.carpeta.is_some() {
                if ui.button("Sacar").clicked() {
                    cambio = Some(AccionCapa::AsignarCarpeta(None));
                }
            } else {
                let siguiente = lista
                    .iter()
                    .filter_map(|c| c.carpeta.map(|k| k.0))
                    .max()
                    .unwrap_or(0)
                    .saturating_add(1);
                if ui
                    .button(format!("{} +", iconos::regular::FOLDER_SIMPLE))
                    .on_hover_text("Agrupar en carpeta")
                    .clicked()
                {
                    cambio = Some(AccionCapa::AsignarCarpeta(Some(IdCarpeta(siguiente))));
                }
            }
        });
        ui.collapsing("Exposición", |ui| {
            let mut activa_exp = activa.exposicion.is_some();
            if ui.checkbox(&mut activa_exp, "Limitar fotogramas").changed() {
                cambio = Some(AccionCapa::CambiarExposicion(if activa_exp {
                    Exposicion::crear(0, 1).ok()
                } else {
                    None
                }));
            }
            if let Some(exp) = activa.exposicion {
                let mut inicio = exp.inicio();
                let mut fin = exp.fin();
                ui.horizontal(|ui| {
                    ui.label("De");
                    let cambio_inicio = ui
                        .add(egui::DragValue::new(&mut inicio).range(0..=fin))
                        .changed();
                    ui.label("a");
                    let cambio_fin = ui
                        .add(egui::DragValue::new(&mut fin).range(inicio..=9999))
                        .changed();
                    if (cambio_inicio || cambio_fin)
                        && let Ok(nueva) = Exposicion::crear(inicio, fin)
                    {
                        cambio = Some(AccionCapa::CambiarExposicion(Some(nueva)));
                    }
                });
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            let mut carpeta_abierta = None;
            for entrada in lista.iter().rev() {
                if entrada.carpeta != carpeta_abierta {
                    carpeta_abierta = entrada.carpeta;
                    if let Some(carpeta) = carpeta_abierta {
                        let visible_carpeta = lista
                            .iter()
                            .any(|c| c.carpeta == Some(carpeta) && c.visible);
                        let ojo = if visible_carpeta {
                            iconos::regular::EYE
                        } else {
                            iconos::regular::EYE_SLASH
                        };
                        ui.horizontal(|ui| {
                            if ui.small_button(ojo).clicked() {
                                cambio = Some(AccionCapa::AlternarVisibilidadCarpeta(carpeta));
                            }
                            ui.strong(format!(
                                "{} Carpeta {}",
                                iconos::regular::FOLDER_SIMPLE,
                                carpeta.0
                            ));
                        });
                    }
                }
                let sangria = if entrada.carpeta.is_some() { "  " } else { "" };
                let recorte = if entrada.recortar {
                    format!("{} ", iconos::regular::ARROW_ELBOW_DOWN_RIGHT)
                } else {
                    String::new()
                };
                let ojo = if entrada.visible {
                    iconos::regular::EYE
                } else {
                    iconos::regular::EYE_SLASH
                };
                let bloqueo = if entrada.bloqueada {
                    " · Bloqueada"
                } else {
                    ""
                };
                let enlace = if entrada.movimiento.is_some() {
                    " · Enlazada"
                } else {
                    ""
                };
                let modo = if entrada.modo == ModoMezcla::Normal {
                    String::new()
                } else {
                    format!(" · {}", entrada.modo.nombre())
                };
                let exp = entrada
                    .exposicion
                    .map(|e| format!(" · {}-{}", e.inicio(), e.fin()))
                    .unwrap_or_default();
                if ui
                    .selectable_label(
                        entrada.id == activa.id,
                        format!(
                            "{sangria}{recorte}{ojo} Capa {}{modo}{exp}{bloqueo}{enlace}",
                            entrada.id.0
                        ),
                    )
                    .clicked()
                {
                    seleccion = Some(entrada.id);
                }
            }
        });
        let id = self.actual;
        let resultado = if let Some(accion) = cambio {
            self.editor.cambiar_capa(id, accion).map(|_| ())
        } else if let Some(capa) = seleccion {
            self.editor.seleccionar_capa(id, capa)
        } else {
            return;
        };
        self.aviso = resultado.and_then(|()| self.restaurar()).err();
    }

    /// @brief Dibuja la barra vertical izquierda con los botones de herramientas.
    /// @param ui Contexto `egui`.
    pub(crate) fn herramientas(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            for (util, icono, nombre) in [
                (Util::Pincel, iconos::regular::PAINT_BRUSH, "Pincel (B)"),
                (Util::Borrador, iconos::regular::ERASER, "Borrador (E)"),
                (Util::Difuminar, iconos::regular::DROP, "Difuminar"),
                (
                    Util::Rectangulo,
                    iconos::regular::SELECTION,
                    "Rectángulo (M)",
                ),
                (Util::Lazo, iconos::regular::LASSO, "Lazo (L)"),
                (
                    Util::Mover,
                    iconos::regular::ARROWS_OUT_CARDINAL,
                    "Mover (V)",
                ),
                (Util::Relleno, iconos::regular::PAINT_BUCKET, "Relleno (G)"),
                (Util::Gotero, iconos::regular::EYEDROPPER, "Cuentagotas (I)"),
            ] {
                if ui
                    .add_sized(
                        [34., 34.],
                        egui::Button::new(egui::RichText::new(icono).size(21.))
                            .selected(self.edicion.util == util),
                    )
                    .on_hover_text(nombre)
                    .clicked()
                {
                    self.edicion.util = util;
                }
            }
        });
    }

    /// @brief Dibuja selector RGB/HSV, radio de pincel y opciones de edición.
    /// @param ui Contexto `egui`.
    /// @param amplio `true` para mostrar el selector expandido; `false` para el botón compacto.
    pub(crate) fn ajustes(&mut self, ui: &mut egui::Ui, amplio: bool) {
        ui.strong("Color RGB / HSV");
        if amplio {
            let [r, g, b] = self.color;
            let mut color = egui::Color32::from_rgb(r, g, b);
            if egui::color_picker::color_picker_color32(
                ui,
                &mut color,
                egui::color_picker::Alpha::Opaque,
            ) {
                self.color = [color.r(), color.g(), color.b()];
            }
        } else {
            ui.color_edit_button_srgb(&mut self.color);
        }
        let [r, g, b] = self.color;
        ui.monospace(format!("#{r:02X}{g:02X}{b:02X}"));
        ui.separator();
        ui.strong(match self.edicion.util {
            Util::Borrador => "Borrador",
            Util::Difuminar => "Difuminar",
            _ => "Pincel",
        });
        if self.punta.is_some() {
            let habilitado = !self.en_trazo();
            ui.add_enabled_ui(habilitado, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Punta importada");
                    ui.checkbox(&mut self.repetir_punta, "Patrón fijo");
                    if ui
                        .add_enabled(!self.en_trazo(), egui::Button::new("Volver a circular"))
                        .clicked()
                    {
                        self.punta = None;
                    }
                })
            });
        }
        ui.add(egui::Slider::new(&mut self.radio, 1..=128).text("Radio (px)"));
        ui.add(
            egui::Slider::new(&mut self.estabilizador, 0..=100)
                .text("Estabilizador")
                .suffix(" %"),
        );
        ui.horizontal_wrapped(|ui| {
            ui.label("Presión");
            ui.selectable_value(&mut self.modo, Presion::Dispositivo, "Auto")
                .on_hover_text("Usa la presión recibida o el radio completo si falta");
            ui.selectable_value(&mut self.modo, Presion::Fija, "Fija")
                .on_hover_text("Ignora la presión del dispositivo");
            ui.selectable_value(&mut self.modo, Presion::Simulada, "Simulada")
                .on_hover_text("Afina los extremos al soltar");
        });
        if let Some(entrada) = self.entrada_pincel {
            match entrada {
                EntradaPincel::Raton => ui.small("Última entrada: ratón"),
                EntradaPincel::Contacto(None) => ui.small("Último contacto sin presión"),
                EntradaPincel::Contacto(Some(p)) => {
                    ui.small(format!("Última presión recibida: {:.1} %", p * 100.))
                }
            };
        }
        ui.collapsing("Tamaño y opacidad", |ui| {
            let a = &mut self.ajustes_presion;
            ui.checkbox(&mut a.tamano, "Tamaño por presión");
            if a.tamano {
                ui.add(
                    egui::Slider::new(&mut a.minimo_tamano, 0..=100)
                        .text("Tamaño mínimo")
                        .suffix(" %"),
                );
            }
            ui.add(
                egui::Slider::new(&mut a.intensidad, 0..=100)
                    .text("Opacidad")
                    .suffix(" %"),
            );
            ui.add(
                egui::Slider::new(&mut a.espaciado, 1..=100)
                    .text("Espaciado")
                    .suffix(" %"),
            );
            ui.add(
                egui::Slider::new(&mut a.flujo, 1..=100)
                    .text("Flujo por sello")
                    .suffix(" %"),
            );
            ui.checkbox(&mut a.opacidad, "Opacidad por presión");
            if a.opacidad {
                ui.add(
                    egui::Slider::new(&mut a.minimo_opacidad, 0..=100)
                        .text("Opacidad mínima")
                        .suffix(" %"),
                );
            }
        });
        if self.modo == Presion::Simulada {
            ui.collapsing("Curva de presión", |ui| {
                for (i, valor) in self.curva_presion.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(["Inicio", "Primer tercio", "Segundo tercio", "Fin"][i]);
                        ui.add(egui::DragValue::new(valor).range(0..=100).suffix(" %"));
                    });
                }
                if ui.button("Restablecer curva").clicked() {
                    self.curva_presion = CURVA_PREDETERMINADA;
                }
            });
        }
        self.panel_malla(ui);
        if self.capas().is_ok_and(|c| c.activa().deformacion.is_some()) {
            return;
        }
        self.opciones(ui);
    }

    /// @brief Dibuja los controles de historial y el último aviso de error.
    /// @param ui Contexto `egui`.
    pub(crate) fn acciones(&mut self, ui: &mut egui::Ui) {
        if ui.button("Deshacer").clicked() {
            self.historial(false);
        }
        if ui.button("Rehacer").clicked() {
            self.historial(true);
        }
        if let Some(error) = self.aviso {
            ui.label(error.to_string());
        }
    }

    /// @brief Procesa entrada si el lienzo está activo, sube textura y dibuja superposiciones.
    /// @param ui Contexto `egui`.
    /// @param area Rectángulo del lienzo en pantalla.
    /// @param uv Coordenadas de textura normalizadas.
    /// @param activo `true` cuando el lienzo puede recibir entrada.
    pub(crate) fn mostrar(&mut self, ui: &egui::Ui, area: Rect, uv: Rect, activo: bool) {
        let guia = self.movimiento.mostrar(ui, area, activo);
        if ui.ctx().current_pass_index() == 0 {
            let recibir = activo
                && !guia
                && !egui::Popup::is_any_open(ui.ctx())
                && (!ui.ctx().text_edit_focused() || self.en_trazo());
            if recibir {
                if let Err(error) = ui.input(|i| self.recibir(area, ui.clip_rect(), &i.events)) {
                    self.cancelar();
                    self.aviso = Some(error);
                }
            } else if self.en_trazo()
                && ui.input(|i| i.events.contains(&Event::WindowFocused(false)))
            {
                self.cancelar();
            }
        }
        self.actualizar();
        if !self.usar_malla_gpu() {
            ui.painter()
                .image(self.textura.id(), area, uv, egui::Color32::WHITE);
        }
        self.movimiento.dibujar(ui, area);
        if self.pose().is_some() {
            self.dibujar_malla(ui, area);
        } else {
            self.edicion.dibujar(ui, area);
            if activo
                && matches!(
                    self.edicion.util,
                    Util::Pincel | Util::Borrador | Util::Difuminar
                )
                && let Some(pos) = ui
                    .input(|i| i.pointer.hover_pos())
                    .filter(|p| ui.clip_rect().contains(*p) && area.contains(*p))
            {
                let radio = area.width() / f32::from(ANCHO) * f32::from(self.radio);
                ui.painter().circle_stroke(pos, radio, (2., Color32::BLACK));
                ui.painter().circle_stroke(pos, radio, (1., Color32::WHITE));
            }
        }
    }
}

#[cfg(test)]
mod pruebas {
    use egui::{
        Event, Key, Modifiers, PointerButton, Rect, TouchDeviceId, TouchId, TouchPhase, pos2, vec2,
    };

    use super::{Pintura, TAMANO, Util, localizar};
    use trazo_core::{AccionCapa, Error};
    use trazo_render::MotorCpu;

    fn area() -> Rect {
        Rect::from_min_size(pos2(10., 20.), vec2(1024., 640.))
    }
    fn boton(x: f32, pulsado: bool) -> Event {
        Event::PointerButton {
            pos: pos2(x, 40.),
            button: PointerButton::Primary,
            pressed: pulsado,
            modifiers: Modifiers::NONE,
        }
    }
    fn tecla(tecla: Key) -> Event {
        Event::Key {
            key: tecla,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        }
    }

    #[test]
    fn interpolar_presion_simulada_como_el_html() {
        let curva = [20, 80, 20, 60];
        for (t, esperada) in [
            (0., 0.2),
            (1. / 6., 0.5),
            (1. / 3., 0.8),
            (0.5, 0.5),
            (2. / 3., 0.2),
            (1., 0.6),
        ] {
            assert!((super::presion_simulada(curva, t) - esperada).abs() <= f32::EPSILON);
        }
        for i in 0..=3000 {
            let t = f64::from(i) / 3000.;
            let anterior = (3. * t.min(1. - t)).clamp(0., 1.) as f32;
            assert_eq!(
                super::presion_simulada(super::CURVA_PREDETERMINADA, t),
                anterior
            );
        }
    }

    #[test]
    fn estabilizar_el_gesto_sin_perder_el_extremo() -> Result<(), Error> {
        let mut filtro = None;
        assert_eq!(
            super::estabilizar(&mut filtro, Some((0, 0)), 0.25),
            Some((0, 0))
        );
        assert_eq!(
            super::estabilizar(&mut filtro, Some((20, 8)), 0.25),
            Some((5, 2))
        );
        assert_eq!(super::estabilizar(&mut filtro, None, 0.25), None);
        assert_eq!(
            super::estabilizar(&mut filtro, Some((20, 8)), 0.25),
            Some((20, 8))
        );
        let mut p = Pintura::crear(&egui::Context::default())?;
        p.estabilizador = 100;
        p.eventos(
            area(),
            &[
                boton(30., true),
                Event::PointerMoved(pos2(170., 40.)),
                boton(170., false),
            ],
        )?;
        assert_eq!(p.raster_activo()?[10 * TAMANO[0] + 80][3], 255);
        p.historial(false);
        assert!(!p.tiene_cambios());
        Ok(())
    }

    #[test]
    fn convertir_coordenadas_con_escala_y_margen() {
        assert_eq!(localizar(area(), pos2(10., 20.)), Some((0, 0)));
        assert_eq!(localizar(area(), pos2(1033.9, 659.9)), Some((511, 319)));
        for x in [9., 1034., f32::NAN, f32::INFINITY] {
            assert_eq!(localizar(area(), pos2(x, 40.)), None);
        }
    }

    #[test]
    fn alternar_herramientas_sin_modificar_el_dibujo() -> Result<(), Error> {
        let mut pintura = Pintura::crear(&egui::Context::default())?;
        for key in [Key::E, Key::B] {
            pintura.eventos(
                area(),
                &[Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
            )?;
            assert_eq!(pintura.edicion.util == Util::Borrador, key == Key::E);
            assert!(!pintura.tiene_cambios());
        }
        Ok(())
    }

    #[test]
    fn reproducir_con_subidas_parciales_identicas_al_lienzo_completo() -> Result<(), Error> {
        use egui::{ColorImage, ImageData};
        use trazo_core::{Animacion, Capa, Capas, Dimensiones};

        let dimensiones = Dimensiones::crear(512, 320)?;
        let mut primero = Capa::crear(dimensiones);
        primero.escribir_pixel(0, 0, [90, 120, 80, 255])?;
        primero.escribir_pixel(510, 318, [90, 180, 80, 128])?;
        let mut segundo = primero.clone();
        segundo.escribir_pixel(510, 318, [0; 4])?;
        segundo.escribir_pixel(511, 319, [20, 100, 90, 212])?;
        let animacion = Animacion::crear(
            vec![
                Capas::inicial(primero),
                Capas::inicial(segundo.clone()),
                Capas::inicial(segundo),
            ],
            4,
        )?;
        let contexto = egui::Context::default();
        let mut pintura = Pintura::crear(&contexto)?;
        contexto.tex_manager().write().take_delta().clear();
        pintura.cargar(animacion, false)?;
        let mut textura = Vec::new();
        for (tiempo, origen) in [
            (0, None),
            (1, Some([510, 318])),
            (2, None),
            (0, Some([510, 318])),
        ] {
            pintura.navegar(tiempo)?;
            pintura.actualizar();
            assert!(pintura.aviso.is_none());
            let mut deltas = contexto.tex_manager().write().take_delta();
            let cambios = deltas.set.remove(&pintura.textura.id()).unwrap_or_default();
            deltas.clear();
            if tiempo == 2 {
                assert!(cambios.is_empty());
            } else {
                let [cambio] = cambios.as_slice() else {
                    return Err(Error::DatosInvalidos);
                };
                assert_eq!(cambio.pos, origen);
                let ImageData::Color(imagen) = &cambio.image;
                if let Some([x, y]) = origen {
                    assert_eq!(imagen.resolution(), [2, 2]);
                    for (fila, pixeles) in imagen.pixels().as_chunks::<2>().0.iter().enumerate() {
                        let inicio = (y + fila) * TAMANO[0] + x;
                        textura[inicio..inicio + 2].copy_from_slice(pixeles);
                    }
                } else {
                    textura = imagen.pixels().to_vec();
                }
            }
            let total = MotorCpu.componer_pistas(
                pintura.editor.documento(),
                tiempo,
                None,
                [0, 0],
                TAMANO,
            )?;
            let esperado = ColorImage::from_rgba_unmultiplied(TAMANO, total.as_flattened());
            assert_eq!(textura, esperado.pixels());
        }
        pintura.tiempo.cebolla = true;
        assert!(pintura.region_al_navegar(pintura.tiempo.posicion).is_none());
        Ok(())
    }

    #[test]
    fn reproducir_canales_con_huecos_y_ocultos() -> Result<(), Error> {
        use egui::{ColorImage, ImageData};
        use trazo_core::{Animacion, Capa, Capas, Dimensiones, Marca};

        let d = Dimensiones::crear(512, 320)?;
        let mut anterior = Capa::crear(d);
        anterior.escribir_pixel(128, 129, [160, 20, 10, 210])?;
        let mut siguiente = Capa::crear(d);
        siguiente.escribir_pixel(129, 129, [40, 70, 190, 160])?;
        let mut fijo = Capa::crear(d);
        fijo.escribir_pixel(128, 129, [10, 180, 70, 128])?;
        fijo.escribir_pixel(0, 0, [20, 50, 90, 255])?;
        let mut oculto = Capa::crear(d);
        oculto.escribir_pixel(511, 319, [255; 4])?;
        let animacion = Animacion::crear(
            vec![
                anterior,
                siguiente,
                fijo.clone(),
                fijo.clone(),
                fijo,
                oculto,
            ]
            .into_iter()
            .map(Capas::inicial)
            .collect(),
            4,
        )?
        .con_marcas(vec![
            Marca {
                espacio: 1,
                ..Marca::default()
            },
            Marca::default(),
            Marca {
                pista: 1,
                ..Marca::default()
            },
            Marca {
                pista: 1,
                ..Marca::default()
            },
            Marca {
                pista: 1,
                ..Marca::default()
            },
            Marca {
                pista: 2,
                oculta: true,
                ..Marca::default()
            },
        ])?;
        let contexto = egui::Context::default();
        let mut pintura = Pintura::crear(&contexto)?;
        contexto.tex_manager().write().take_delta().clear();
        pintura.cargar(animacion, false)?;
        let mut textura = Vec::new();
        for (paso, tiempo) in [0, 1, 2, 0].into_iter().enumerate() {
            pintura.navegar(tiempo)?;
            pintura.actualizar();
            assert!(pintura.aviso.is_none());
            let mut deltas = contexto.tex_manager().write().take_delta();
            let cambios = deltas.set.remove(&pintura.textura.id()).unwrap_or_default();
            deltas.clear();
            let [cambio] = cambios.as_slice() else {
                return Err(Error::DatosInvalidos);
            };
            let ImageData::Color(imagen) = &cambio.image;
            if paso == 0 {
                assert_eq!(cambio.pos, None);
                textura = imagen.pixels().to_vec();
            } else {
                let [x, y] = cambio.pos.ok_or(Error::DatosInvalidos)?;
                let ancho = imagen.resolution()[0];
                assert_eq!([x, y], [if paso == 2 { 129 } else { 128 }, 129]);
                assert_eq!(imagen.resolution(), [if paso == 3 { 2 } else { 1 }, 1]);
                let inicio = y * TAMANO[0] + x;
                textura[inicio..inicio + ancho].copy_from_slice(imagen.pixels());
            }
            let completo = MotorCpu.componer_pistas(
                pintura.editor.documento(),
                tiempo,
                None,
                [0, 0],
                TAMANO,
            )?;
            let esperado = ColorImage::from_rgba_unmultiplied(TAMANO, completo.as_flattened());
            assert_eq!(textura, esperado.pixels());
        }
        Ok(())
    }

    #[test]
    fn materializar_la_vista_solo_durante_el_gesto() -> Result<(), Error> {
        let mut pintura = Pintura::crear(&egui::Context::default())?;
        let bytes_lienzo = TAMANO[0] * TAMANO[1] * 4;
        assert_eq!(pintura.previa.capacity(), 0);
        assert_eq!(pintura.textura.byte_size(), 4);
        pintura.eventos(area(), &[boton(30., true)])?;
        assert_eq!(pintura.previa.capacity() * 4, bytes_lienzo);
        assert_eq!(pintura.capas()?.activa().pixeles.contar_bloques(), 0);
        pintura.actualizar();
        assert!(pintura.aviso.is_none());
        assert_eq!(pintura.textura.byte_size(), bytes_lienzo);
        pintura.eventos(area(), &[boton(30., false)])?;
        assert_eq!(pintura.previa.capacity(), 0);
        assert!(pintura.tiene_cambios());
        pintura.eventos(area(), &[tecla(Key::Z)])?;
        pintura.actualizar();
        assert!(pintura.aviso.is_none());
        assert_eq!(pintura.previa.capacity(), 0);
        assert_eq!(pintura.textura.byte_size(), 4);
        pintura.eventos(area(), &[boton(30., true), tecla(Key::Escape)])?;
        pintura.actualizar();
        assert_eq!(pintura.previa.capacity(), 0);
        assert_eq!(pintura.textura.byte_size(), 4);
        Ok(())
    }

    #[test]
    fn limitar_pincel_y_borrador_al_rectangulo() -> Result<(), Error> {
        let mut pintura = Pintura::crear(&egui::Context::default())?;
        pintura.edicion.util = Util::Rectangulo;
        pintura.eventos(area(), &[boton(30., true), boton(34., false)])?;
        pintura.eventos(area(), &[boton(32., true), boton(32., false)])?;
        let fila = 10 * TAMANO[0];
        assert_eq!(
            pintura
                .raster_activo()?
                .iter()
                .filter(|p| p[3] != 0)
                .count(),
            3
        );
        assert_eq!(pintura.raster_activo()?[fila + 10][3], 255);
        pintura.edicion.util = Util::Borrador;
        pintura.eventos(area(), &[boton(32., true), boton(32., false)])?;
        assert!(pintura.raster_activo()?.iter().all(|p| p[3] == 0));
        pintura.eventos(area(), &[tecla(Key::Z), tecla(Key::D)])?;
        assert_eq!(pintura.raster_activo()?[fila + 11][3], 255);
        assert!(pintura.edicion.mascara.is_none());
        Ok(())
    }

    #[test]
    fn deshacer_trazo_completo_y_borrador() -> Result<(), Error> {
        let mut pintura = Pintura::crear(&egui::Context::default())?;
        pintura.radio = 1;
        pintura.eventos(
            area(),
            &[
                boton(10., true),
                Event::PointerMoved(pos2(400., 40.)),
                boton(1033., false),
            ],
        )?;
        let fila = 10 * TAMANO[0];
        let original = pintura.raster_activo()?;
        assert!(original[fila..fila + 512].iter().all(|p| p[3] == 255));
        pintura.eventos(area(), &[tecla(Key::Z)])?;
        assert!(pintura.raster_activo()?.iter().all(|p| *p == [0; 4]));
        pintura.eventos(area(), &[tecla(Key::Y)])?;
        assert_eq!(pintura.raster_activo()?, original);
        pintura.edicion.util = Util::Borrador;
        pintura.eventos(area(), &[boton(266., true), boton(266., false)])?;
        assert_eq!(pintura.raster_activo()?[fila + 128], [0; 4]);
        pintura.eventos(area(), &[tecla(Key::Z)])?;
        assert_eq!(pintura.raster_activo()?, original);
        Ok(())
    }

    #[test]
    fn borrar_solo_la_capa_activa() -> Result<(), Error> {
        let mut pintura = Pintura::crear(&egui::Context::default())?;
        let id = pintura.editor.documento().primero();
        let pulsacion = [boton(266., true), boton(266., false)];
        pintura.color = [255, 0, 0];
        pintura.eventos(area(), &pulsacion)?;
        pintura.editor.cambiar_capa(id, AccionCapa::Duplicar)?;
        pintura.restaurar()?;
        pintura.edicion.util = Util::Borrador;
        pintura.eventos(area(), &pulsacion)?;
        assert_eq!(pintura.raster_activo()?[10 * TAMANO[0] + 128], [0; 4]);
        assert_eq!(
            MotorCpu.componer_region(
                pintura.capas()?,
                &pintura.raster_activo()?,
                [128, 10],
                [1, 1]
            )?,
            [[255, 0, 0, 255]]
        );
        pintura.eventos(area(), &[tecla(Key::Z)])?;
        assert_eq!(
            pintura.raster_activo()?[10 * TAMANO[0] + 128],
            [255, 0, 0, 255]
        );
        pintura
            .editor
            .cambiar_capa(id, AccionCapa::AlternarVisibilidad)?;
        assert_eq!(
            pintura.eventos(area(), &pulsacion),
            Err(Error::CapaInvalida)
        );
        Ok(())
    }

    #[test]
    fn cancelar_contacto_al_perder_foco_con_lienzo_inactivo() -> Result<(), Error> {
        let contexto = egui::Context::default();
        let mut pintura = Pintura::crear(&contexto)?;
        let posicion = pos2(100., 40.);
        let contacto = |phase| Event::Touch {
            device_id: TouchDeviceId(1),
            id: TouchId(1),
            phase,
            pos: posicion,
            force: Some(0.5),
        };
        pintura.eventos(area(), &[contacto(TouchPhase::Start)])?;
        assert!(pintura.en_trazo());
        let entrada = egui::RawInput {
            events: vec![Event::WindowFocused(false)],
            ..Default::default()
        };
        let mut salida = contexto.run_ui(entrada, |ui| {
            pintura.mostrar(
                ui,
                area(),
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                false,
            );
        });
        salida.textures_delta.clear();
        assert!(!pintura.en_trazo());
        pintura.eventos(area(), &[contacto(TouchPhase::End)])?;
        assert!(!pintura.tiene_cambios());
        Ok(())
    }

    #[test]
    fn cancelar_sin_confirmar_ni_unir_secciones() -> Result<(), Error> {
        let mut pintura = Pintura::crear(&egui::Context::default())?;
        for evento in [
            tecla(Key::Escape),
            Event::WindowFocused(false),
            Event::PointerGone,
        ] {
            pintura.eventos(area(), &[boton(12., true), evento, boton(700., false)])?;
            assert!(!pintura.tiene_cambios());
            assert!(pintura.raster_activo()?.iter().all(|p| *p == [0; 4]));
        }
        pintura.eventos(
            area(),
            &[
                boton(12., true),
                Event::PointerMoved(pos2(1., 1.)),
                boton(700., false),
            ],
        )?;
        assert_eq!(pintura.raster_activo()?[10 * TAMANO[0] + 150], [0; 4]);
        Ok(())
    }

    #[test]
    fn no_pintar_al_pulsar_paneles_con_zoom() -> Result<(), Error> {
        let mut p = Pintura::crear(&egui::Context::default())?;
        let visible = Rect::from_min_size(pos2(120., 20.), vec2(400., 300.));
        p.recibir(area(), visible, &[boton(30., true), boton(300., false)])?;
        assert!(!p.tiene_cambios());
        p.recibir(area(), visible, &[boton(300., true), boton(300., false)])?;
        assert!(p.tiene_cambios());
        Ok(())
    }

    #[test]
    fn simular_por_distancia_sin_depender_de_los_eventos() -> Result<(), Error> {
        let mut p = Pintura::crear(&egui::Context::default())?;
        p.modo = super::Presion::Simulada;
        p.eventos(area(), &[boton(30., true), boton(630., false)])?;
        let a = p.raster_activo()?;
        assert_eq!(a[14 * TAMANO[0] + 12][3], 0);
        assert_eq!(a[14 * TAMANO[0] + 160][3], 255);
        p.historial(false);
        assert!(!p.tiene_cambios());
        p.eventos(
            area(),
            &[
                boton(30., true),
                Event::PointerMoved(pos2(130., 40.)),
                boton(630., false),
            ],
        )?;
        assert_eq!(p.raster_activo()?, a);
        Ok(())
    }

    #[test]
    fn acumular_flujo_sin_superar_la_opacidad_del_trazo() -> Result<(), Error> {
        let mut p = Pintura::crear(&egui::Context::default())?;
        p.radio = 2;
        p.ajustes_presion.flujo = 50;
        p.ajustes_presion.intensidad = 50;
        p.eventos(area(), &[boton(100., true), boton(102., false)])?;
        let capa = &p.capas()?.activa().pixeles;
        assert_eq!(capa.leer_pixel(44, 10)?[3], 64);
        assert_eq!(capa.leer_pixel(45, 10)?[3], 96);
        p.historial(false);
        assert!(!p.tiene_cambios());
        Ok(())
    }

    #[test]
    fn difuminar_y_deshacer_en_un_solo_paso() -> Result<(), Error> {
        let mut p = Pintura::crear(&egui::Context::default())?;
        let id = p.actual;
        let rojo = [240, 20, 10, 255];
        p.editor.trazar(id, [(45, 10, rojo)])?;
        p.restaurar()?;
        p.edicion.util = Util::Difuminar;
        p.radio = 2;
        p.eventos(area(), &[boton(100., true), boton(100., false)])?;
        let capa = &p.capas()?.activa().pixeles;
        assert_eq!(capa.leer_pixel(45, 10)?, [240, 20, 10, 28]);
        assert_eq!(capa.leer_pixel(46, 10)?, [240, 20, 10, 28]);
        assert_eq!(capa.leer_pixel(47, 10)?, [0; 4]);
        p.historial(false);
        assert_eq!(p.capas()?.activa().pixeles.leer_pixel(45, 10)?, rojo);
        assert_eq!(p.capas()?.activa().pixeles.leer_pixel(46, 10)?, [0; 4]);
        p.historial(true);
        assert_eq!(
            p.capas()?.activa().pixeles.leer_pixel(46, 10)?,
            [240, 20, 10, 28]
        );
        Ok(())
    }

    #[test]
    fn distinguir_entrada_recibida_de_presion_del_pincel() -> Result<(), Error> {
        use super::EntradaPincel;

        let mut p = Pintura::crear(&egui::Context::default())?;
        p.modo = super::Presion::Fija;
        let contacto = |phase, force| Event::Touch {
            device_id: TouchDeviceId(1),
            id: TouchId(1),
            phase,
            pos: pos2(100., 40.),
            force,
        };
        assert_eq!(p.entrada_pincel, None);
        for presion in [Some(0.), Some(0.5), None] {
            p.eventos(
                area(),
                &[
                    contacto(TouchPhase::Start, presion),
                    boton(100., true),
                    contacto(TouchPhase::End, None),
                    boton(100., false),
                ],
            )?;
            assert_eq!(p.entrada_pincel, Some(EntradaPincel::Contacto(presion)));
        }
        p.eventos(area(), &[boton(130., true), boton(130., false)])?;
        assert_eq!(p.entrada_pincel, Some(EntradaPincel::Raton));
        Ok(())
    }

    #[test]
    fn respetar_presion_cero_y_cancelacion_tactil() -> Result<(), Error> {
        let mut pintura = Pintura::crear(&egui::Context::default())?;
        let contacto = |phase, force| Event::Touch {
            device_id: TouchDeviceId(1),
            id: TouchId(1),
            phase,
            pos: pos2(100., 40.),
            force,
        };
        pintura.eventos(
            area(),
            &[
                contacto(TouchPhase::Start, Some(0.)),
                boton(100., true),
                contacto(TouchPhase::End, None),
                boton(100., false),
            ],
        )?;
        assert!(!pintura.tiene_cambios());
        pintura.modo = super::Presion::Fija;
        pintura.eventos(
            area(),
            &[
                contacto(TouchPhase::Start, Some(0.)),
                contacto(TouchPhase::End, None),
            ],
        )?;
        assert!(pintura.tiene_cambios());
        pintura.historial(false);
        pintura.modo = super::Presion::Dispositivo;
        pintura.eventos(
            area(),
            &[
                contacto(TouchPhase::Start, Some(0.5)),
                contacto(TouchPhase::Cancel, None),
            ],
        )?;
        assert!(!pintura.tiene_cambios());
        pintura.eventos(
            area(),
            &[
                contacto(TouchPhase::Start, Some(0.5)),
                contacto(TouchPhase::End, None),
            ],
        )?;
        let centro = 10 * TAMANO[0] + 45;
        assert_eq!(pintura.raster_activo()?[centro + 2][3], 255);
        assert_eq!(pintura.raster_activo()?[centro + 3][3], 0);
        Ok(())
    }
    #[test]
    fn aplicar_opacidad_del_trazo_una_vez_y_rehacer() -> Result<(), Error> {
        let mut p = Pintura::crear(&egui::Context::default())?;
        p.ajustes_presion.tamano = false;
        p.ajustes_presion.opacidad = true;
        p.ajustes_presion.intensidad = 50;
        let contacto = |phase, force| Event::Touch {
            device_id: TouchDeviceId(1),
            id: TouchId(1),
            phase,
            pos: pos2(100., 40.),
            force,
        };
        p.eventos(
            area(),
            &[
                contacto(TouchPhase::Start, Some(0.5)),
                contacto(TouchPhase::End, None),
            ],
        )?;
        let centro = 10 * TAMANO[0] + 45;
        assert_eq!(p.raster_activo()?[centro + 5][3], 64);
        p.historial(false);
        assert_eq!(p.raster_activo()?[centro][3], 0);
        p.historial(true);
        assert_eq!(p.raster_activo()?[centro][3], 64);
        Ok(())
    }
    #[test]
    fn pintar_con_punta_asimetrica_y_deshacer() -> Result<(), Error> {
        let mut p = Pintura::crear(&egui::Context::default())?;
        p.radio = 2;
        p.cargar_punta(trazo_core::PuntaPincel::crear(
            trazo_core::Dimensiones::crear(3, 1)?,
            vec![255, 128, 0],
        )?);
        p.eventos(area(), &[boton(100., true), boton(100., false)])?;
        let centro = 10 * TAMANO[0] + 45;
        let pixeles = p.raster_activo()?;
        assert_eq!(
            [
                pixeles[centro - 1][3],
                pixeles[centro][3],
                pixeles[centro + 1][3]
            ],
            [255, 128, 0]
        );
        assert_eq!(pixeles[centro - TAMANO[0]][3], 0);
        p.historial(false);
        assert_eq!(p.raster_activo()?[centro][3], 0);
        p.historial(true);
        assert_eq!(p.raster_activo()?[centro][3], 128);
        Ok(())
    }
}
