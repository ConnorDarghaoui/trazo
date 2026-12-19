//! @file projects.rs
//! @brief Operaciones asíncronas de guardado, apertura y recuperación.

use std::io;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use trazo_core::{Animacion, Capas};
use trazo_io::{
    abrir_animacion, autoguardar, guardar_incremental, importar_imagen, importar_legacy,
    importar_punta, recuperar_animacion, recuperar_autoguardado,
};

use crate::painting::Pintura;

const INTERVALO: Duration = Duration::from_secs(60);

/// @brief Tipo de operación de archivo soportada por la ventana.
#[derive(PartialEq, Clone, Copy)]
enum Accion {
    Guardar,
    Automatico,
    Restaurar,
    Importar,
    Imagen,
    ImportarCapa,
    ImportarPunta,
    Exportar,
    ExportarCapa,
    Abrir,
    Recuperar,
}

enum ResultadoArchivo {
    Documento(Animacion),
    Punta(trazo_core::PuntaPincel),
}

/// @brief Tarea de E/S en segundo plano con señal atómica de cancelación.
struct Trabajo {
    accion: Accion,
    ruta: PathBuf,
    cancelar: Arc<AtomicBool>,
    hilo: JoinHandle<io::Result<ResultadoArchivo>>,
}

/// @brief Gestor de una sola operación de archivo concurrente por ventana.
pub(super) struct Archivos {
    nombre: String,
    medio: String,
    actual: Option<PathBuf>,
    trabajo: Option<Trabajo>,
    confirmar: Option<Accion>,
    aviso: String,
    pub(super) proximo: Instant,
    copia: Option<(PathBuf, Animacion)>,
}

impl Archivos {
    /// @brief Inicializa el gestor con ruta predeterminada `dibujo.trazo`.
    /// @return Estado inicial sin tareas activas.
    pub(super) fn crear() -> Self {
        Self {
            nombre: "dibujo.trazo".into(),
            medio: "dibujo.png".into(),
            actual: None,
            trabajo: None,
            confirmar: None,
            aviso: String::new(),
            proximo: Instant::now() + INTERVALO,
            copia: None,
        }
    }

    /// @brief Indica si hay una operación de E/S en curso.
    /// @return `true` mientras exista un hilo activo.
    pub(super) fn ocupado(&self) -> bool {
        self.trabajo.is_some()
    }

    /// @brief Indica si la edición del lienzo debe bloquearse por confirmación o carga.
    /// @return `true` si hay confirmación pendiente o una apertura/recuperación en curso.
    pub(super) fn bloquea_edicion(&self) -> bool {
        self.confirmar.is_some()
            || self.trabajo.as_ref().is_some_and(|t| {
                !matches!(
                    t.accion,
                    Accion::Guardar | Accion::Automatico | Accion::Exportar | Accion::ExportarCapa
                )
            })
    }

    /// @brief Lanza en segundo plano el guardado, apertura o recuperación sobre una instantánea.
    /// @param accion Operación solicitada.
    /// @param pintura Estado actual del lienzo del cual se clona la instantánea.
    /// @return `Ok(())` al lanzar el hilo o error de ruta/creación.
    fn iniciar(&mut self, accion: Accion, pintura: &Pintura) -> io::Result<()> {
        let ruta = if accion == Accion::Automatico {
            self.actual
                .clone()
                .unwrap_or_else(|| PathBuf::from(&self.nombre))
        } else if matches!(
            accion,
            Accion::Imagen
                | Accion::ImportarCapa
                | Accion::ImportarPunta
                | Accion::Exportar
                | Accion::ExportarCapa
        ) {
            PathBuf::from(&self.medio)
        } else {
            PathBuf::from(&self.nombre)
        };
        if !matches!(
            accion,
            Accion::Importar
                | Accion::Imagen
                | Accion::ImportarCapa
                | Accion::ImportarPunta
                | Accion::Exportar
                | Accion::ExportarCapa
        ) && ruta.extension().is_none_or(|e| e != "trazo")
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Indica una ruta .trazo",
            ));
        }
        let destino = ruta.clone();
        if accion == Accion::ImportarPunta {
            let hilo = thread::Builder::new()
                .spawn(move || importar_punta(&destino).map(ResultadoArchivo::Punta))?;
            self.trabajo = Some(Trabajo {
                accion,
                ruta,
                cancelar: Arc::new(AtomicBool::new(false)),
                hilo,
            });
            self.aviso = "Cargando punta…".into();
            return Ok(());
        }
        let capa = if accion == Accion::ExportarCapa {
            if ruta.extension().and_then(|e| e.to_str()).is_none_or(|e| {
                !["png", "jpg", "jpeg", "webp"]
                    .iter()
                    .any(|f| e.eq_ignore_ascii_case(f))
            }) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Usa PNG, JPEG o WebP para exportar una capa",
                ));
            }
            Capas::inicial(
                pintura
                    .capas()
                    .map_err(io::Error::other)?
                    .activa()
                    .pixeles
                    .clone(),
            )
            .into()
        } else {
            pintura.capturar().map_err(io::Error::other)?
        };
        let posicion = if accion == Accion::ExportarCapa {
            0
        } else {
            pintura.posicion_exportacion()
        };
        let base = if accion == Accion::Automatico {
            let previa = self
                .copia
                .as_ref()
                .filter(|(r, _)| r == &ruta)
                .map(|(_, a)| a);
            if previa == Some(&capa) {
                return Ok(());
            }
            previa.cloned()
        } else if self.actual.as_ref() == Some(&ruta) {
            pintura.guardada.clone()
        } else {
            None
        };
        let cancelar = Arc::new(AtomicBool::new(false));
        let solicitado = cancelar.clone();
        let hilo = thread::Builder::new().spawn(move || {
            let resultado = match accion {
                Accion::Automatico => {
                    autoguardar(&destino, &capa, base.as_ref())?;
                    Ok(capa)
                }
                Accion::Restaurar => recuperar_autoguardado(&destino, capa.dimensiones()),
                Accion::Imagen | Accion::ImportarCapa => {
                    Ok(Capas::inicial(importar_imagen(&destino, Some(capa.dimensiones()))?).into())
                }
                Accion::Exportar | Accion::ExportarCapa => {
                    crate::media::exportar_animacion(&destino, &capa, posicion, || {
                        solicitado.load(Ordering::Relaxed)
                    })?;
                    Ok(capa)
                }
                Accion::Importar => importar_legacy(&destino, capa.dimensiones()),
                Accion::Abrir => abrir_animacion(&destino, capa.dimensiones()),
                Accion::Recuperar => recuperar_animacion(&destino, capa.dimensiones()),
                Accion::Guardar => {
                    guardar_incremental(&destino, &capa, base.as_ref(), || {
                        solicitado.load(Ordering::Relaxed)
                    })?;
                    Ok(capa)
                }
                Accion::ImportarPunta => {
                    return Err(io::Error::other("Acción de archivo incompatible"));
                }
            };
            resultado.map(ResultadoArchivo::Documento)
        })?;
        self.trabajo = Some(Trabajo {
            accion,
            ruta,
            hilo,
            cancelar,
        });
        self.aviso = "Procesando…".into();
        Ok(())
    }

    /// @brief Recoge el resultado del hilo finalizado y actualiza el estado del lienzo.
    /// @param pintura Estado del lienzo donde aplicar la carga o confirmar el guardado.
    /// @return `Ok(())` o el error producido por la operación.
    fn terminar(&mut self, pintura: &mut Pintura) -> io::Result<()> {
        let Some(trabajo) = self.trabajo.take() else {
            return Ok(());
        };
        let capa = trabajo
            .hilo
            .join()
            .map_err(|_| io::Error::other("Falló la tarea de archivo"))??;
        let capa = match capa {
            ResultadoArchivo::Documento(capa) => capa,
            ResultadoArchivo::Punta(punta) => {
                pintura.cargar_punta(punta);
                self.aviso = "Punta cargada".into();
                return Ok(());
            }
        };
        match trabajo.accion {
            Accion::Automatico => {
                self.copia = Some((trabajo.ruta, capa));
                self.aviso = "Autoguardado de recuperación".into();
                return Ok(());
            }
            Accion::Guardar => {
                pintura.guardada = Some(capa);
                self.aviso = if pintura.tiene_cambios() {
                    "Guardado con cambios posteriores"
                } else {
                    "Guardado"
                }
                .into();
            }
            Accion::Exportar | Accion::ExportarCapa => {
                self.aviso = "Exportado".into();
                return Ok(());
            }
            Accion::ImportarPunta => {
                return Err(io::Error::other("Resultado de punta incompatible"));
            }
            Accion::ImportarCapa => {
                pintura
                    .importar_capa(capa.fotogramas()[0].activa().pixeles.clone())
                    .map_err(io::Error::other)?;
                self.aviso = "Capa importada".into();
                return Ok(());
            }
            Accion::Abrir
            | Accion::Recuperar
            | Accion::Restaurar
            | Accion::Importar
            | Accion::Imagen => {
                let recuperada = trabajo.accion != Accion::Abrir;
                if trabajo.accion == Accion::Restaurar {
                    self.copia = Some((trabajo.ruta.clone(), capa.clone()));
                }
                pintura.cargar(capa, recuperada).map_err(io::Error::other)?;
                if recuperada {
                    self.nombre = trabajo
                        .ruta
                        .with_extension("recuperado.trazo")
                        .to_string_lossy()
                        .into_owned();
                    self.actual = None;
                    self.aviso = "Guarda el resultado en un archivo nuevo.".into();
                    return Ok(());
                }
                self.aviso = "Abierto".into();
            }
        }
        self.actual = Some(trabajo.ruta);
        Ok(())
    }

    pub(super) fn revisar_autoguardado(&mut self, pintura: &Pintura, ahora: Instant) {
        if ahora < self.proximo {
            return;
        }
        self.proximo = ahora + INTERVALO;
        if !self.ocupado()
            && self.confirmar.is_none()
            && !pintura.en_trazo()
            && pintura.tiene_cambios()
            && let Err(e) = self.iniciar(Accion::Automatico, pintura)
        {
            self.aviso = e.to_string();
        }
    }

    /// @brief Dibuja la barra de archivo, procesa atajos (`Ctrl+S`) y sondea tareas terminadas.
    /// @param ui Contexto de interfaz `egui`.
    /// @param pintura Estado del lienzo asociado.
    pub(super) fn mostrar(&mut self, ui: &mut egui::Ui, pintura: &mut Pintura) {
        if self.trabajo.as_ref().is_some_and(|t| t.hilo.is_finished())
            && let Err(error) = self.terminar(pintura)
        {
            self.aviso = error.to_string();
        }
        ui.horizontal_wrapped(|ui| {
            let mut iniciar = None;
            if self.confirmar.is_some() {
                ui.label("Al abrir se perderán los cambios sin guardar.");
                if ui.button("Cancelar").clicked() {
                    self.confirmar = None;
                }
                if ui.button("Descartar y abrir").clicked() {
                    iniciar = self.confirmar.take();
                }
            } else {
                ui.add_enabled_ui(!self.ocupado() && !pintura.en_trazo(), |ui| {
                    ui.label("Proyecto");
                    if ui.text_edit_singleline(&mut self.nombre).changed() {
                        self.aviso.clear();
                    }
                    if ui.button("Guardar").clicked()
                        || ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S))
                    {
                        iniciar = Some(Accion::Guardar);
                    }
                    ui.label("Imagen o secuencia");
                    ui.text_edit_singleline(&mut self.medio);
                    if ui.button("Exportar").clicked() {
                        iniciar = Some(Accion::Exportar);
                    }
                    if ui
                        .add_enabled(pintura.editable(), egui::Button::new("Importar capa"))
                        .clicked()
                    {
                        iniciar = Some(Accion::ImportarCapa);
                    }
                    if ui
                        .button("Importar punta")
                        .on_hover_text("Usa la ruta de imagen indicada arriba")
                        .clicked()
                    {
                        iniciar = Some(Accion::ImportarPunta);
                    }
                    if ui.button("Exportar capa").clicked() {
                        iniciar = Some(Accion::ExportarCapa);
                    }
                    for (etiqueta, accion) in [
                        ("Abrir imagen", Accion::Imagen),
                        ("Abrir", Accion::Abrir),
                        ("Recuperar anterior", Accion::Recuperar),
                        ("Abrir automático", Accion::Restaurar),
                        ("Importar 6.9", Accion::Importar),
                    ] {
                        if ui.button(etiqueta).clicked() {
                            if pintura.tiene_cambios() {
                                self.confirmar = Some(accion);
                            } else {
                                iniciar = Some(accion);
                            }
                        }
                    }
                });
            }
            if let Some(accion) = iniciar
                && !self.ocupado()
                && !pintura.en_trazo()
                && let Err(error) = self.iniciar(accion, pintura)
            {
                self.aviso = error.to_string();
            }
            if let Some(trabajo) = &self.trabajo
                && matches!(
                    trabajo.accion,
                    Accion::Guardar | Accion::Exportar | Accion::ExportarCapa
                )
                && ui.button("Cancelar operación").clicked()
            {
                trabajo.cancelar.store(true, Ordering::Relaxed);
            }
            if pintura.tiene_cambios() {
                ui.label("Sin guardar");
            }
            ui.label(&self.aviso);
        });
    }
}

#[cfg(test)]
mod pruebas {
    use super::{Accion, Archivos, Pintura};
    use std::fs;
    use tempfile::tempdir;
    use trazo_core::Capas;

    #[test]
    fn importar_capa_y_exportar_sin_cambiar_el_proyecto() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = tempdir()?;
        let origen = dir.path().join("origen.png");
        let destino = dir.path().join("destino.png");
        let color = [10, 20, 30, 180];
        trazo_io::exportar(
            &origen,
            trazo_core::Dimensiones::crear(1, 1)?,
            24,
            1,
            |_| Ok(vec![color]),
            || false,
        )?;
        let mut archivos = Archivos::crear();
        let mut pintura = Pintura::crear(&egui::Context::default())?;
        archivos.medio = origen.to_string_lossy().into_owned();
        archivos.iniciar(Accion::ImportarCapa, &pintura)?;
        archivos.terminar(&mut pintura)?;
        assert!(pintura.tiene_cambios());
        assert_eq!(pintura.capas()?.lista().len(), 2);
        assert_eq!(pintura.capas()?.activa().pixeles.leer_pixel(0, 0)?, color);
        archivos.medio = destino.to_string_lossy().into_owned();
        archivos.iniciar(Accion::Exportar, &pintura)?;
        assert!(!archivos.bloquea_edicion());
        archivos.terminar(&mut pintura)?;
        assert_eq!(
            trazo_io::importar_imagen(&destino, None)?.leer_pixel(0, 0)?,
            color
        );
        assert!(pintura.tiene_cambios() && archivos.actual.is_none());
        Ok(())
    }

    #[test]
    fn conservar_edicion_posterior_y_recuperar_sin_sobrescribir()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempdir()?;
        let ruta = dir.path().join("obra.trazo");
        let mut archivos = Archivos::crear();
        archivos.nombre = ruta.to_string_lossy().into_owned();
        let mut pintura = Pintura::crear(&egui::Context::default())?;
        let mut capa = pintura.capas()?.activa().pixeles.clone();
        capa.escribir_pixel(10, 15, [9; 4])?;
        pintura.cargar(Capas::inicial(capa.clone()).into(), true)?;
        archivos.iniciar(Accion::Guardar, &pintura)?;
        let mut modificada = capa.clone();
        modificada.escribir_pixel(10, 15, [5; 4])?;
        pintura.cargar(Capas::inicial(modificada.clone()).into(), true)?;
        archivos.terminar(&mut pintura)?;
        assert!(pintura.tiene_cambios());
        assert!(pintura.guardada.as_ref() == Some(&Capas::inicial(capa.clone()).into()));
        archivos.iniciar(Accion::Guardar, &pintura)?;
        archivos.terminar(&mut pintura)?;
        assert!(!pintura.tiene_cambios());
        archivos.iniciar(Accion::Abrir, &pintura)?;
        archivos.terminar(&mut pintura)?;
        assert!(pintura.capas()?.activa().pixeles == modificada);
        fs::write(&ruta, b"truncado")?;
        archivos.iniciar(Accion::Abrir, &pintura)?;
        assert!(archivos.terminar(&mut pintura).is_err());
        assert!(pintura.capas()?.activa().pixeles == modificada);
        archivos.iniciar(Accion::Recuperar, &pintura)?;
        archivos.terminar(&mut pintura)?;
        assert!(pintura.capas()?.activa().pixeles == capa);
        assert!(pintura.tiene_cambios());
        archivos.iniciar(Accion::Guardar, &pintura)?;
        archivos.terminar(&mut pintura)?;
        assert_eq!(fs::read(&ruta)?, b"truncado");
        assert!(ruta.with_extension("recuperado.trazo").try_exists()?);
        Ok(())
    }

    #[test]
    fn autoguardar_sin_marcar_como_guardado() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempdir()?;
        let ruta = dir.path().join("sesion.trazo");
        let mut archivos = Archivos::crear();
        archivos.nombre = ruta.to_string_lossy().into_owned();
        let mut pintura = Pintura::crear(&egui::Context::default())?;
        let mut capa = pintura.capas()?.activa().pixeles.clone();
        capa.escribir_pixel(42, 7, [1, 2, 3, 255])?;
        pintura.cargar(Capas::inicial(capa.clone()).into(), true)?;
        archivos.revisar_autoguardado(&pintura, archivos.proximo - super::INTERVALO);
        assert!(!archivos.ocupado());
        archivos.revisar_autoguardado(&pintura, archivos.proximo);
        assert!(archivos.ocupado() && !archivos.bloquea_edicion());
        archivos.terminar(&mut pintura)?;
        assert!(pintura.tiene_cambios());
        assert!(!ruta.try_exists()?);
        archivos.revisar_autoguardado(&pintura, archivos.proximo);
        assert!(!archivos.ocupado());
        archivos.iniciar(Accion::Restaurar, &pintura)?;
        archivos.terminar(&mut pintura)?;
        assert!(pintura.capas()?.activa().pixeles == capa);
        assert!(archivos.actual.is_none() && pintura.tiene_cambios());
        Ok(())
    }
}
