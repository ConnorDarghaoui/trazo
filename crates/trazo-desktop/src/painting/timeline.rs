//! @file timeline.rs
//! @brief Pistas, espacios, grupos y reproducción con reloj monotónico.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use trazo_core::{
    Animacion, Documento, Error, FPS_INICIALES, IdFotograma, MAX_FOTOGRAMAS, MAX_PISTAS,
};
use trazo_render::MotorCpu;

use super::Pintura;
use crate::icons::iconos::regular;

struct Marcha {
    inicio: Instant,
    proximo: Instant,
    desde: usize,
    inversa: bool,
    rango: std::ops::Range<usize>,
}

pub(super) struct Tiempo {
    pub(super) fps: u32,
    pub(super) cebolla: bool,
    pub(super) posicion: usize,
    pub(super) vacio: bool,
    miniaturas: VecDeque<(IdFotograma, egui::TextureHandle)>,
    bucle: bool,
    inicio: usize,
    ancho: f32,
    seguir: Option<(u8, usize)>,
    marcha: Option<Marcha>,
}

impl Default for Tiempo {
    fn default() -> Self {
        Self {
            fps: FPS_INICIALES,
            cebolla: false,
            posicion: 0,
            vacio: false,
            miniaturas: VecDeque::new(),
            bucle: true,
            inicio: 0,
            ancho: 72.,
            seguir: None,
            marcha: None,
        }
    }
}

/// @brief Tiempo hasta la siguiente frontera de fotograma, redondeado hacia arriba.
fn demora_fotograma(lapso: Duration, fps: u32) -> Duration {
    let frecuencia = u128::from(fps);
    let resto = (lapso.as_nanos() * frecuencia) % 1_000_000_000;
    Duration::from_nanos((1_000_000_000 - resto).div_ceil(frecuencia) as u64)
}

/// @brief Deriva la posición absoluta y el fin de reproducción sin acumular deriva.
fn avanzar(
    desde: usize,
    total: usize,
    fps: u32,
    lapso: Duration,
    inversa: bool,
    bucle: bool,
) -> (usize, bool) {
    let pasos = lapso.as_nanos() * u128::from(fps) / 1_000_000_000;
    let ultimo = total - 1;
    let origen = if inversa { ultimo - desde } else { desde };
    let indice = origen as u128 + pasos;
    let fin = !bucle && indice >= total as u128;
    let posicion = if fin {
        ultimo
    } else {
        (indice % total as u128) as usize
    };
    (if inversa { ultimo - posicion } else { posicion }, fin)
}

impl Tiempo {
    pub(super) fn invalidar(&mut self, id: IdFotograma) {
        self.miniaturas.retain(|(clave, _)| *clave != id);
    }
    pub(super) fn limpiar(&mut self) {
        self.miniaturas.clear();
    }

    fn miniatura(
        &mut self,
        ui: &egui::Ui,
        doc: &Documento,
        id: IdFotograma,
        tiempo: usize,
        disponible: &mut bool,
    ) -> Result<Option<egui::TextureId>, Error> {
        if let Some(i) = self.miniaturas.iter().position(|(clave, _)| *clave == id) {
            let entrada = self.miniaturas.remove(i).ok_or(Error::DatosInvalidos)?;
            let textura = entrada.1.id();
            self.miniaturas.push_front(entrada);
            return Ok(Some(textura));
        }
        if !*disponible || self.marcha.is_some() {
            return Ok(None);
        }
        *disponible = false;
        let datos = MotorCpu.miniatura(doc.capas(id)?, tiempo as u32)?;
        let imagen = egui::ColorImage::from_rgba_unmultiplied([32, 20], datos.as_flattened());
        if self.miniaturas.len() == 64 {
            self.miniaturas.pop_back();
        }
        let textura = ui
            .ctx()
            .load_texture("thumbnail", imagen, egui::TextureOptions::LINEAR);
        let clave = textura.id();
        self.miniaturas.push_front((id, textura));
        ui.ctx().request_repaint();
        Ok(Some(clave))
    }
}

impl Pintura {
    /// @brief Obtiene una instantánea coherente del canal para guardar.
    pub(crate) fn capturar(&self) -> Result<Animacion, Error> {
        self.editor.documento().capturar(self.tiempo.fps)
    }

    /// @brief Devuelve el próximo instante que puede cambiar el fotograma visible.
    pub(crate) fn proximo_fotograma(&self) -> Option<Instant> {
        self.tiempo.marcha.as_ref().map(|marcha| marcha.proximo)
    }

    pub(crate) fn reproduciendo(&self) -> bool {
        self.tiempo.marcha.is_some()
    }

    pub(crate) fn editable(&self) -> bool {
        !self.reproduciendo() && !self.tiempo.vacio && self.editor.documento().visible(self.pista())
    }

    fn pista(&self) -> u8 {
        self.editor.documento().marcas()[self.actual.indice()].pista
    }

    pub(super) fn navegar(&mut self, indice: usize) -> Result<(), Error> {
        let doc = self.editor.documento();
        if let Some(id) = doc.en_tiempo(self.pista(), indice) {
            if id != self.actual || self.tiempo.vacio {
                self.actual = id;
                self.tiempo.vacio = false;
                self.tiempo.posicion = indice;
                self.sincronizar();
            }
        } else if !self.tiempo.vacio || self.tiempo.posicion != indice {
            self.tiempo.vacio = true;
            self.tiempo.posicion = indice;
            self.invalidar();
        }
        Ok(())
    }

    fn organizar(&mut self, ui: &mut egui::Ui) -> Result<(), Error> {
        let pista = self.pista();
        let doc = self.editor.documento();
        let primero = doc.inicio_pista(pista).ok_or(Error::DatosInvalidos)?;
        let mut marca = doc.marcas()[self.actual.indice()];
        let mut visible = doc.visible(pista);
        let mut nuevo = false;
        let mut grupo = false;
        ui.horizontal_wrapped(|ui| {
            nuevo = ui
                .add_enabled(
                    doc.pistas() < MAX_PISTAS && doc.contar_fotogramas() < MAX_FOTOGRAMAS,
                    egui::Button::new("+ Pista"),
                )
                .clicked();
            ui.checkbox(&mut visible, "Visible");
            ui.add_enabled_ui(!self.tiempo.vacio, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.add_enabled(
                        primero != self.actual.indice(),
                        egui::Checkbox::new(&mut marca.unir, "Unir al anterior"),
                    );
                    grupo = ui.button("Ver grupo").clicked();
                    ui.label("Espacio");
                    ui.add(egui::DragValue::new(&mut marca.espacio).range(
                        0..=MAX_FOTOGRAMAS - doc.duracion(pista)
                            + usize::from(doc.marcas()[self.actual.indice()].espacio),
                    ));
                });
            });
        });
        if nuevo {
            self.actual = self.editor.crear_pista(self.actual)?;
        } else if visible != doc.visible(pista) {
            let mut primera = doc.marcas()[primero];
            primera.oculta = !visible;
            self.editor
                .cambiar_marca(doc.fotograma(primero)?, primera)?;
        } else if grupo {
            let rango = doc.grupo(self.actual)?;
            let inicio = Instant::now();
            self.tiempo.marcha = Some(Marcha {
                inicio,
                proximo: inicio,
                desde: 0,
                inversa: false,
                rango,
            });
            return Ok(());
        } else if marca != doc.marcas()[self.actual.indice()] {
            self.editor.cambiar_marca(self.actual, marca)?;
        } else {
            return Ok(());
        }
        self.tiempo.limpiar();
        self.restaurar()
    }

    /// @brief Regla y pistas con una ventana de columnas independiente del cabezal.
    fn celdas(&mut self, ui: &mut egui::Ui, indice: &mut usize, total: usize) -> Result<(), Error> {
        use egui::{Align2, Color32, FontId, Rect, Sense, pos2, vec2};
        const MARGEN: f32 = 84.;
        const ACENTO: Color32 = Color32::from_rgb(255, 170, 85);
        let doc = self.editor.documento();
        let pista = self.pista();
        let paso = self.tiempo.ancho;
        let columnas = (((ui.available_width() - MARGEN - 16.) / paso) as usize).max(1);
        let limite = total.saturating_sub(columnas);
        let inicio = &mut self.tiempo.inicio;
        if self.tiempo.seguir != Some((pista, *indice)) {
            *inicio = (*inicio).clamp(indice.saturating_sub(columnas - 1), *indice);
            self.tiempo.seguir = Some((pista, *indice));
        }
        *inicio = (*inicio).min(limite);
        if limite > 0 {
            ui.horizontal(|ui| {
                ui.label("Desplazar");
                ui.spacing_mut().slider_width = (ui.available_width() - 12.).max(32.);
                ui.add(egui::Slider::new(inicio, 0..=limite).show_value(false));
            });
        }
        let inicio = *inicio;
        let fin = (inicio + columnas).min(total);
        let (regla, respuesta) =
            ui.allocate_exact_size(vec2(ui.available_width(), 20.), Sense::click_and_drag());
        let x = regla.left() + MARGEN;
        let columna = |t: usize| x + (t - inicio) as f32 * paso;
        let tiempo = |px: f32| (inicio + ((px - x) / paso).max(0.) as usize).min(fin - 1);
        if (respuesta.clicked() || respuesta.dragged() || respuesta.drag_started())
            && let Some(pos) = respuesta.interact_pointer_pos()
            && (pos.x >= x || respuesta.dragged())
        {
            self.tiempo.marcha = None;
            *indice = tiempo(pos.x);
        }
        let texto = |ui: &egui::Ui, pos, nombre: String, color| {
            ui.painter().text(
                pos,
                Align2::CENTER_CENTER,
                nombre,
                FontId::proportional(13.),
                color,
            );
        };
        texto(
            ui,
            pos2(regla.left() + 37., regla.center().y),
            "Pistas".into(),
            Color32::LIGHT_GRAY,
        );
        for t in inicio..fin {
            let centro = pos2(columna(t) + paso / 2., regla.center().y);
            if t == *indice {
                ui.painter().rect_filled(
                    Rect::from_center_size(centro, vec2(paso - 2., 20.)),
                    3.,
                    ACENTO,
                );
            }
            texto(
                ui,
                centro,
                (t + 1).to_string(),
                if t == *indice {
                    Color32::BLACK
                } else {
                    Color32::LIGHT_GRAY
                },
            );
        }
        let mut destino = None;
        let mut mover = None;
        let mut disponible = !self.en_trazo();
        let mut restantes = 64usize;
        egui::ScrollArea::vertical()
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for canal in (0..doc.pistas()).rev() {
                    let (fila, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 44.), Sense::hover());
                    if !ui.is_rect_visible(fila) {
                        continue;
                    }
                    let cabecera = Rect::from_min_size(fila.min, vec2(MARGEN - 5., 44.));
                    let nombre = if doc.visible(canal) {
                        format!("Pista {}", canal + 1)
                    } else {
                        format!("P{} oculta", canal + 1)
                    };
                    if ui
                        .put(cabecera, egui::Button::new(nombre).selected(pista == canal))
                        .clicked()
                    {
                        destino = doc
                            .en_tiempo(canal, *indice)
                            .or_else(|| doc.en_tiempo(canal, 0));
                    }
                    let mut dibujos = doc.recorrer_pista(canal, inicio..fin + 1).peekable();
                    for t in inicio..fin {
                        let celda =
                            Rect::from_min_size(pos2(columna(t), fila.top()), vec2(paso - 2., 44.));
                        let id = dibujos.next().flatten();
                        let r = ui.interact(
                            celda,
                            ui.scope_id().with((canal, t)),
                            Sense::click_and_drag(),
                        );
                        let activo = t == *indice && canal == pista;
                        let color = if activo {
                            Color32::from_rgb(63, 96, 157)
                        } else if r.hovered() {
                            Color32::from_gray(80)
                        } else if id.is_some() {
                            Color32::from_gray(56)
                        } else {
                            Color32::from_gray(32)
                        };
                        ui.painter().rect_filled(celda, 3., color);
                        if let Some(id) = id {
                            let marca = doc.marcas()[id.indice()];
                            if restantes > 0 {
                                restantes -= 1;
                                match self.tiempo.miniatura(ui, doc, id, t, &mut disponible) {
                                    Ok(Some(imagen)) => {
                                        let rect =
                                            Rect::from_center_size(celda.center(), vec2(48., 30.));
                                        ui.painter().rect_filled(rect, 1., Color32::WHITE);
                                        ui.painter().image(
                                            imagen,
                                            rect,
                                            Rect::from_min_max(egui::Pos2::ZERO, pos2(1., 1.)),
                                            Color32::WHITE,
                                        );
                                    }
                                    Err(e) => self.aviso = Some(e),
                                    _ => {}
                                }
                            }
                            if marca.unir
                                || (t + 1 < total
                                    && dibujos
                                        .peek()
                                        .copied()
                                        .flatten()
                                        .is_some_and(|sig| doc.marcas()[sig.indice()].unir))
                            {
                                ui.painter().hline(
                                    celda.left() - 1. ..=celda.right() + 1.,
                                    celda.bottom() - 2.,
                                    (3., Color32::LIGHT_BLUE),
                                );
                            }
                            if r.dragged() || r.drag_stopped() {
                                self.tiempo.marcha = None;
                                if let Some(pos) = r
                                    .interact_pointer_pos()
                                    .filter(|p| fila.contains(*p) && p.x >= x && p.x < columna(fin))
                                {
                                    let objetivo = tiempo(pos.x);
                                    let valido = doc.en_tiempo(canal, objetivo).is_some();
                                    ui.painter().vline(
                                        columna(objetivo),
                                        fila.y_range(),
                                        (3., if valido { ACENTO } else { Color32::RED }),
                                    );
                                    if valido && r.drag_stopped() {
                                        mover = Some((id, objetivo));
                                    }
                                }
                            }
                        }
                        if r.clicked() {
                            *indice = t;
                            destino = id.or_else(|| doc.en_tiempo(canal, 0));
                        }
                        if t == *indice {
                            ui.painter()
                                .vline(celda.left(), fila.y_range(), (2., ACENTO));
                        }
                    }
                }
            });
        if let Some((id, t)) = mover {
            self.editor.mover_fotograma(id, t)?;
            self.actual = id;
            self.tiempo.limpiar();
            return self.restaurar();
        }
        if let Some(id) = destino {
            self.tiempo.marcha = None;
            self.actual = id;
            self.tiempo.vacio = true;
        }
        self.navegar(*indice)
    }

    fn anexar(&mut self, duplicar: bool) -> Result<(), Error> {
        self.actual = if duplicar {
            self.editor.duplicar_fotograma(self.actual)?
        } else {
            self.editor.crear_fotograma(self.actual)?
        };
        self.restaurar()
    }

    /// @brief Muestra el transporte y las columnas visibles.
    pub(crate) fn linea(&mut self, ui: &mut egui::Ui) {
        ui.add_enabled_ui(!self.reproduciendo(), |ui| {
            if let Err(error) = self.organizar(ui) {
                self.aviso = Some(error);
            }
        });
        let doc = self.editor.documento();
        let total = (0..doc.pistas())
            .map(|p| doc.duracion(p))
            .max()
            .unwrap_or(1);
        let visible = doc.visible(self.pista());
        let puede_anexar =
            doc.contar_fotogramas() < MAX_FOTOGRAMAS && doc.duracion(self.pista()) < MAX_FOTOGRAMAS;
        if !ui.is_enabled() {
            self.tiempo.marcha = None;
        }
        let mut indice = self.tiempo.posicion;
        let mut anexo = None;
        let atajo = |tecla| {
            ui.is_enabled()
                && !ui.ctx().text_edit_focused()
                && !egui::Popup::is_any_open(ui.ctx())
                && ui.input(|i| i.key_pressed(tecla))
        };
        let izquierda = atajo(egui::Key::ArrowLeft) || atajo(egui::Key::Comma);
        let derecha = atajo(egui::Key::ArrowRight) || atajo(egui::Key::Period);
        if atajo(egui::Key::Home) || atajo(egui::Key::End) {
            self.tiempo.marcha = None;
            indice = if atajo(egui::Key::Home) { 0 } else { total - 1 };
        }
        ui.horizontal_wrapped(|ui| {
            for (icono, texto, delta) in [
                (regular::ARROW_LEFT, "Anterior", -1),
                (regular::ARROW_RIGHT, "Siguiente", 1),
            ] {
                if ui.button(icono).on_hover_text(texto).clicked()
                    || (delta < 0 && izquierda)
                    || (delta > 0 && derecha)
                {
                    self.tiempo.marcha = None;
                    indice = indice.saturating_add_signed(delta).min(total - 1);
                }
            }
            for (icono, texto, inversa) in [
                (regular::REWIND, "Reproducir hacia atrás", true),
                (regular::PLAY, "Reproducir", false),
            ] {
                if ui
                    .add_enabled(total > 1, egui::Button::new(icono))
                    .on_hover_text(texto)
                    .clicked()
                {
                    if !self.tiempo.bucle
                        && ((!inversa && indice == total - 1) || (inversa && indice == 0))
                    {
                        indice = if inversa { total - 1 } else { 0 };
                    }
                    let inicio = Instant::now();
                    self.tiempo.marcha = Some(Marcha {
                        inicio,
                        proximo: inicio,
                        desde: indice,
                        rango: 0..total,
                        inversa,
                    });
                }
            }
            if ui.button(regular::PAUSE).on_hover_text("Pausar").clicked() {
                self.tiempo.marcha = None;
            }
            for (icono, texto, duplicar) in [
                (regular::PLUS, "Nuevo fotograma al final", false),
                (regular::COPY, "Duplicar al final", true),
            ] {
                if ui
                    .add_enabled(
                        !self.reproduciendo() && puede_anexar && (!duplicar || !self.tiempo.vacio),
                        egui::Button::new(format!(
                            "{icono} {}",
                            if duplicar { "Duplicar" } else { "Nuevo" }
                        )),
                    )
                    .on_hover_text(texto)
                    .clicked()
                {
                    anexo = Some(duplicar);
                }
            }
            ui.add_enabled(
                !self.reproduciendo(),
                egui::DragValue::new(&mut self.tiempo.fps)
                    .range(1..=120)
                    .suffix(" fps"),
            );
            ui.checkbox(&mut self.tiempo.bucle, "Bucle");
            if ui.checkbox(&mut self.tiempo.cebolla, "Cebolla").changed() {
                self.invalidar();
            }
            ui.label(format!("F{} / {total}", indice + 1));
            ui.label("Ancho");
            ui.add(
                egui::DragValue::new(&mut self.tiempo.ancho)
                    .range(54.0..=128.0)
                    .suffix(" px"),
            );
            if self.tiempo.vacio {
                ui.label("Espacio vacío");
            } else if !visible {
                ui.label("Pista oculta");
            }
        });
        if let Some(marcha) = &mut self.tiempo.marcha {
            let ahora = Instant::now();
            let lapso = ahora.duration_since(marcha.inicio);
            let (posicion, fin) = avanzar(
                marcha.desde,
                marcha.rango.len(),
                self.tiempo.fps,
                lapso,
                marcha.inversa,
                self.tiempo.bucle,
            );
            indice = posicion + marcha.rango.start;
            if fin {
                self.tiempo.marcha = None;
            } else {
                marcha.proximo = ahora + demora_fotograma(lapso, self.tiempo.fps);
            }
        }
        let resultado = if let Some(duplicar) = anexo {
            self.anexar(duplicar)
        } else {
            self.celdas(ui, &mut indice, total)
        };
        if let Err(error) = resultado {
            self.tiempo.marcha = None;
            self.aviso = Some(error);
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::{Duration, Pintura, avanzar, demora_fotograma};
    use trazo_core::Error;

    #[test]
    fn arrastrar_regla_y_dibujo_con_raton() -> Result<(), Error> {
        let contexto = egui::Context::default();
        let mut p = Pintura::crear(&contexto)?;
        let primero = p.actual;
        p.anexar(false)?;
        p.anexar(false)?;
        let mut origen = egui::Pos2::ZERO;
        let mut pase =
            |p: &mut Pintura, x: f32, y: f32, pulsado: Option<bool>| -> Result<(), Error> {
                let pos = origen + egui::vec2(x, y);
                let mut datos = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800., 200.),
                    )),
                    ..Default::default()
                };
                datos.events.push(egui::Event::PointerMoved(pos));
                if let Some(pressed) = pulsado {
                    datos.events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                let mut resultado = Ok(());
                let mut salida = contexto.run_ui(datos, |ui| {
                    origen = ui.next_widget_position();
                    let mut indice = p.tiempo.posicion;
                    resultado = p.celdas(ui, &mut indice, 3);
                });
                salida.textures_delta.clear();
                resultado
            };
        pase(&mut p, 0., 0., None)?;
        for y in [10., 45.] {
            pase(&mut p, 120., y, Some(true))?;
            pase(&mut p, 195., y, None)?;
            pase(&mut p, 195., y, Some(false))?;
            assert_eq!(p.tiempo.posicion, 1);
        }
        assert_eq!(p.actual, primero);
        p.historial(false);
        assert_eq!(p.tiempo.posicion, 0);
        Ok(())
    }

    #[test]
    fn no_editar_huecos_ni_perder_la_pista_al_rehacer() -> Result<(), Error> {
        let mut p = Pintura::crear(&egui::Context::default())?;
        let inicial = p.actual;
        p.editor.cambiar_marca(
            inicial,
            trazo_core::Marca {
                espacio: 4,
                ..Default::default()
            },
        )?;
        p.anexar(true)?;
        assert_eq!(p.tiempo.posicion, 5);
        p.navegar(2)?;
        assert!(!p.editable());
        p.navegar(5)?;
        assert!(p.editable());
        p.actual = p.editor.crear_pista(p.actual)?;
        p.restaurar()?;
        assert_eq!(p.pista(), 1);
        p.historial(false);
        assert_eq!(p.pista(), 0);
        assert_eq!(p.tiempo.posicion, 5);
        p.historial(true);
        assert_eq!(p.pista(), 1);
        assert_eq!(p.tiempo.posicion, 0);
        Ok(())
    }

    #[test]
    fn acotar_cache_y_reusar_texturas() -> Result<(), Error> {
        let contexto = egui::Context::default();
        let mut p = Pintura::crear(&contexto)?;
        for _ in 0..64 {
            p.editor.duplicar_fotograma(p.actual)?;
        }
        let mut resultado = Ok(());
        let mut salida = contexto.run_ui(Default::default(), |ui| {
            resultado = (|| {
                let doc = p.editor.documento();
                let mut disponible = true;
                let inicial = p.tiempo.miniatura(ui, doc, p.actual, 0, &mut disponible)?;
                assert!(inicial.is_some() && !disponible);
                assert_eq!(
                    p.tiempo.miniatura(ui, doc, p.actual, 0, &mut disponible)?,
                    inicial
                );
                for i in 1..=64 {
                    disponible = true;
                    p.tiempo
                        .miniatura(ui, doc, doc.fotograma(i)?, i, &mut disponible)?;
                }
                assert_eq!(p.tiempo.miniaturas.len(), 64);
                assert!(!p.tiempo.miniaturas.iter().any(|(id, _)| *id == p.actual));
                Ok(())
            })();
        });
        salida.textures_delta.clear();
        resultado
    }

    #[test]
    fn programar_fronteras_exactas_a_24_y_120_fps() {
        for fps in [24, 120] {
            let mut lapso = Duration::ZERO;
            for paso in 1..=fps {
                let demora = demora_fotograma(lapso, fps);
                let antes = lapso + demora - Duration::from_nanos(1);
                lapso += demora;
                assert_eq!(
                    avanzar(0, 1440, fps, antes, false, true).0,
                    paso as usize - 1
                );
                assert_eq!(avanzar(0, 1440, fps, lapso, false, true).0, paso as usize);
            }
            assert_eq!(lapso, Duration::from_secs(1));
        }
    }

    #[test]
    fn respetar_frecuencia_sentido_y_fin() {
        let paso = Duration::from_millis(250);
        assert_eq!(avanzar(1, 5, 8, paso, false, false), (3, false));
        assert_eq!(avanzar(1, 5, 8, paso, true, true), (4, false));
        assert_eq!(avanzar(1, 5, 8, paso, true, false), (0, true));
        assert_eq!(
            avanzar(0, 1440, 24, Duration::from_secs(60), false, true),
            (0, false)
        );
    }

    #[test]
    fn editar_copia_y_volver_al_destino_del_historial() -> Result<(), Error> {
        let mut p = Pintura::crear(&egui::Context::default())?;
        p.anexar(true)?;
        p.color = [255; 3];
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(512., 320.));
        let eventos = [true, false].map(|pressed| egui::Event::PointerButton {
            pos: egui::pos2(0.5, 0.5),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        p.eventos(area, &eventos)?;
        assert_eq!(p.raster_activo()?[0], [255; 4]);
        p.navegar(0)?;
        assert_eq!(p.raster_activo()?[0], [0; 4]);
        p.historial(false);
        assert_eq!(p.actual.indice(), 1);
        p.historial(false);
        assert_eq!(p.actual.indice(), 0);
        assert!(!p.tiene_cambios());
        p.historial(true);
        p.historial(true);
        assert_eq!(p.raster_activo()?[0], [255; 4]);
        p.anexar(false)?;
        assert_eq!(p.raster_activo()?[0], [0; 4]);
        p.historial(false);
        assert_eq!(p.raster_activo()?[0], [255; 4]);
        p.historial(true);
        assert_eq!(p.raster_activo()?[0], [0; 4]);
        Ok(())
    }
}
