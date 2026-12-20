//! @file timeline.rs
//! @brief Pistas, espacios, grupos y reproducción con reloj monotónico.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use trazo_core::{
    Animacion, Documento, Error, FPS_INICIALES, IdFotograma, MAX_FOTOGRAMAS, MAX_PISTAS,
};
use trazo_render::{Cebolla, MotorCpu};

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
    pub(super) alcance_cebolla: Cebolla,
    pub(super) posicion: usize,
    pub(super) vacio: bool,
    miniaturas: VecDeque<(IdFotograma, egui::TextureHandle)>,
    bucle: bool,
    inicio: usize,
    ancho: f32,
    seguir: Option<(u8, usize)>,
    marcha: Option<Marcha>,
    seleccion: Vec<IdFotograma>,
    plegados: Vec<IdFotograma>,
    confirmar_borrado: bool,
}

impl Default for Tiempo {
    fn default() -> Self {
        Self {
            fps: FPS_INICIALES,
            cebolla: false,
            alcance_cebolla: Cebolla {
                anteriores: 1,
                futuros: 1,
            },
            posicion: 0,
            vacio: false,
            miniaturas: VecDeque::new(),
            bucle: true,
            inicio: 0,
            ancho: 72.,
            seguir: None,
            marcha: None,
            seleccion: Vec::new(),
            plegados: Vec::new(),
            confirmar_borrado: false,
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

/// @brief Agrupa tiempos plegados que ninguna otra pista necesita mostrar.
fn columnas_plegadas(
    doc: &Documento,
    total: usize,
    plegados: &[IdFotograma],
) -> Vec<std::ops::Range<usize>> {
    let mut ocultar = [false; MAX_FOTOGRAMAS];
    let mut proteger = [false; MAX_FOTOGRAMAS];
    for pista in 0..doc.pistas() {
        let mut grupo_plegado = false;
        for (t, id) in doc.recorrer_pista(pista, 0..total).enumerate() {
            if let Some(id) = id {
                let marca = doc.marcas()[id.indice()];
                if !marca.unir {
                    grupo_plegado = plegados.contains(&id);
                }
                let fin = t + 1 + usize::from(marca.espacio);
                if grupo_plegado {
                    ocultar[t..fin].fill(true);
                } else {
                    proteger[t..fin].fill(true);
                }
            }
        }
    }
    let mut columnas: Vec<std::ops::Range<usize>> = Vec::new();
    let mut anterior = false;
    for t in 0..total {
        let plegado = ocultar[t] && !proteger[t];
        if plegado
            && anterior
            && let Some(r) = columnas.last_mut()
        {
            r.end = t + 1;
        } else {
            columnas.push(t..t + 1);
        }
        anterior = plegado;
    }
    columnas
}

impl Tiempo {
    pub(super) fn invalidar(&mut self, id: IdFotograma) {
        self.miniaturas.retain(|(clave, _)| *clave != id);
    }
    pub(super) fn limpiar(&mut self) {
        self.miniaturas.clear();
        self.seleccion.clear();
        self.plegados.clear();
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
        !self.tiempo.confirmar_borrado
            && !self.reproduciendo()
            && !self.tiempo.vacio
            && self.editor.documento().visible(self.pista())
    }

    fn pista(&self) -> u8 {
        self.editor.documento().marcas()[self.actual.indice()].pista
    }

    pub(super) fn navegar(&mut self, indice: usize) -> Result<(), Error> {
        let doc = self.editor.documento();
        if let Some(id) = doc.en_tiempo(self.pista(), indice) {
            if id != self.actual || self.tiempo.vacio {
                let region = self.region_al_navegar(indice);
                self.actual = id;
                self.tiempo.vacio = false;
                self.tiempo.posicion = indice;
                self.sincronizar();
                if let Some(region) = region {
                    self.pendiente = region;
                }
            }
        } else if !self.tiempo.vacio || self.tiempo.posicion != indice {
            let region = self.region_al_navegar(indice);
            self.tiempo.vacio = true;
            self.tiempo.posicion = indice;
            if let Some(region) = region {
                self.pendiente = region;
            } else {
                self.invalidar();
            }
        }
        Ok(())
    }

    fn seleccionar_fotograma(
        &mut self,
        id: IdFotograma,
        t: usize,
        mods: egui::Modifiers,
    ) -> Result<(), Error> {
        let doc = self.editor.documento();
        let pista = doc.marcas()[id.indice()].pista;
        let misma = pista == self.pista();
        if !misma || !mods.command && !mods.shift {
            self.tiempo.seleccion.clear();
        }
        if mods.shift && misma {
            let ancla = doc.posicion(self.actual)?;
            self.tiempo.seleccion = doc
                .recorrer_pista(pista, ancla.min(t)..ancla.max(t) + 1)
                .flatten()
                .collect();
            return Ok(());
        }
        if mods.command {
            if misma && self.tiempo.seleccion.is_empty() && !self.tiempo.vacio {
                self.tiempo.seleccion.push(self.actual);
            }
            let lista = &mut self.tiempo.seleccion;
            if let Some(i) = lista.iter().position(|&x| x == id) {
                lista.remove(i);
            } else {
                lista.push(id);
            }
        }
        self.tiempo.marcha = None;
        self.actual = id;
        self.tiempo.vacio = true;
        self.navegar(t)
    }

    fn borrar_seleccion(&mut self) -> Result<(), Error> {
        if self.tiempo.seleccion.is_empty() && !self.tiempo.vacio {
            self.tiempo.seleccion.push(self.actual);
        }
        self.actual = self
            .editor
            .eliminar_fotogramas(&self.tiempo.seleccion, self.actual)?;
        self.tiempo.limpiar();
        self.restaurar()
    }

    fn organizar(&mut self, ui: &mut egui::Ui) -> Result<(), Error> {
        let pista = self.pista();
        let doc = self.editor.documento();
        let primero = doc.inicio_pista(pista).ok_or(Error::DatosInvalidos)?;
        let mut marca = doc.marcas()[self.actual.indice()];
        let mut visible = doc.visible(pista);
        let mut nuevo = false;
        let mut grupo = false;
        let rango = doc.grupo(self.actual)?;
        let inicio_grupo = doc.en_tiempo(pista, rango.start);
        let plegado = inicio_grupo.is_some_and(|id| self.tiempo.plegados.contains(&id));
        let permite_plegar = doc.recorrer_pista(pista, rango).flatten().take(2).count() == 2;
        let mut plegar = false;
        ui.horizontal_wrapped(|ui| {
            nuevo = ui
                .add_enabled(
                    doc.pistas() < MAX_PISTAS && doc.contar_fotogramas() < MAX_FOTOGRAMAS,
                    egui::Button::new("+ Canal"),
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
                    plegar = ui
                        .add_enabled(
                            permite_plegar,
                            egui::Button::new(if plegado {
                                "Desplegar grupo"
                            } else {
                                "Plegar grupo"
                            }),
                        )
                        .clicked();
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
        } else if plegar && let Some(id) = inicio_grupo {
            if plegado {
                self.tiempo.plegados.retain(|&otro| otro != id);
            } else {
                self.tiempo.plegados.push(id);
            }
            self.tiempo.seguir = None;
            return Ok(());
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
        let plegadas = (!self.tiempo.plegados.is_empty())
            .then(|| columnas_plegadas(doc, total, &self.tiempo.plegados));
        let rango = |c: usize| plegadas.as_ref().map_or(c..c + 1, |lista| lista[c].clone());
        let columna_actual = |t: usize| {
            plegadas
                .as_ref()
                .map_or(t, |lista| lista.partition_point(|r| r.end <= t))
        };
        let total_columnas = plegadas.as_ref().map_or(total, Vec::len);
        let cabezal = columna_actual(*indice);
        let limite = total_columnas.saturating_sub(columnas);
        let inicio = &mut self.tiempo.inicio;
        if self.tiempo.seguir != Some((pista, *indice)) {
            *inicio = (*inicio).clamp(cabezal.saturating_sub(columnas - 1), cabezal);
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
        let fin = (inicio + columnas).min(total_columnas);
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
            let c = tiempo(pos.x);
            let r = rango(c);
            let fraccion = ((pos.x - columna(c)) / paso).clamp(0., 1.);
            *indice = r.start + ((fraccion * r.len() as f32) as usize).min(r.len() - 1);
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
            "Canales".into(),
            Color32::LIGHT_GRAY,
        );
        for t in inicio..fin {
            let centro = pos2(columna(t) + paso / 2., regla.center().y);
            if rango(t).contains(indice) {
                ui.painter().rect_filled(
                    Rect::from_center_size(centro, vec2(paso - 2., 20.)),
                    3.,
                    ACENTO,
                );
            }
            texto(
                ui,
                centro,
                if rango(t).len() > 1 {
                    format!("{}–{}", rango(t).start + 1, rango(t).end)
                } else {
                    (rango(t).start + 1).to_string()
                },
                if rango(t).contains(indice) {
                    Color32::BLACK
                } else {
                    Color32::LIGHT_GRAY
                },
            );
        }
        let mut destino = None;
        let mut arrastre = None;
        let mut objetivo = None;
        let puntero = ui.input(|i| i.pointer.interact_pos());
        let mut seleccionar = None;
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
                    if let Some(pos) = puntero.filter(|&p| {
                        fila.contains(p)
                            && ui.clip_rect().contains(p)
                            && p.x >= x
                            && p.x < columna(fin)
                    }) {
                        let c = tiempo(pos.x);
                        let tramo = rango(c);
                        let despues = pos.x > columna(c) + paso * 0.3;
                        let instante = if despues { tramo.end - 1 } else { tramo.start };
                        objetivo = Some((
                            canal,
                            instante,
                            despues,
                            tramo.len() > 1,
                            fila,
                            ui.clip_rect(),
                            columna(c),
                        ));
                    }
                    let cabecera = Rect::from_min_size(fila.min, vec2(MARGEN - 5., 44.));
                    let nombre = if doc.visible(canal) {
                        format!("Canal {}", canal + 1)
                    } else {
                        format!("Canal {} oculto", canal + 1)
                    };
                    if ui
                        .put(cabecera, egui::Button::new(nombre).selected(pista == canal))
                        .clicked()
                    {
                        destino = doc
                            .en_tiempo(canal, *indice)
                            .or_else(|| doc.en_tiempo(canal, 0));
                    }
                    let mut dibujos = doc
                        .recorrer_pista(canal, rango(inicio).start..(rango(fin - 1).end + 1))
                        .peekable();
                    for t in inicio..fin {
                        let celda =
                            Rect::from_min_size(pos2(columna(t), fila.top()), vec2(paso - 2., 44.));
                        let tramo = rango(t);
                        let id = if tramo.len() == 1 {
                            dibujos.next().flatten()
                        } else {
                            dibujos
                                .by_ref()
                                .take(tramo.len())
                                .find_map(|id| id)
                                .and_then(|id| {
                                    let usado =
                                        doc.posicion(id).ok()?.saturating_sub(tramo.start) + 1;
                                    dibujos.by_ref().take(tramo.len() - usado).for_each(drop);
                                    Some(id)
                                })
                        };
                        let instante = id
                            .and_then(|id| {
                                if tramo.len() == 1 {
                                    Some(tramo.start)
                                } else {
                                    doc.posicion(id).ok()
                                }
                            })
                            .unwrap_or(tramo.start);
                        let r = ui.interact(
                            celda,
                            ui.scope_id().with((canal, t)),
                            Sense::click_and_drag(),
                        );
                        let activo = tramo.contains(indice) && canal == pista;
                        let color = if activo {
                            Color32::from_rgb(63, 96, 157)
                        } else if id.is_some_and(|id| self.tiempo.seleccion.contains(&id)) {
                            Color32::from_rgb(75, 110, 117)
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
                                match self
                                    .tiempo
                                    .miniatura(ui, doc, id, instante, &mut disponible)
                                {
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
                            if tramo.len() > 1 {
                                ui.painter().circle_filled(
                                    celda.right_top() + vec2(-8., 8.),
                                    4.,
                                    ACENTO,
                                );
                            }
                            if tramo.len() == 1 && (r.dragged() || r.drag_stopped()) {
                                self.tiempo.marcha = None;
                                arrastre = Some((id, canal, r.drag_stopped(), false));
                            }
                            let cabecera_grupo = if marca.unir {
                                // Si el inicio quedó fuera de la vista, permite tomar el grupo
                                // desde el primer dibujo visible.
                                if t == inicio || tramo.len() > 1 {
                                    doc.grupo(id).ok().and_then(|r| {
                                        doc.en_tiempo(canal, r.start).map(|id| (id, r.start))
                                    })
                                } else {
                                    None
                                }
                            } else {
                                let siguiente = if tramo.len() == 1 && marca.espacio == 0 {
                                    dibujos.peek().copied().flatten()
                                } else {
                                    doc.en_tiempo(canal, instante + 1 + usize::from(marca.espacio))
                                };
                                siguiente
                                    .filter(|sig| doc.marcas()[sig.indice()].unir)
                                    .map(|_| (id, instante))
                            };
                            if let Some((primero, inicio_grupo)) = cabecera_grupo {
                                let encabezado =
                                    Rect::from_min_size(celda.min, vec2(celda.width(), 14.));
                                let r = ui.interact(
                                    encabezado,
                                    ui.scope_id()
                                        .with(("group_header", canal, primero.indice())),
                                    Sense::click_and_drag(),
                                );
                                ui.painter().rect_filled(
                                    encabezado,
                                    3.,
                                    Color32::from_rgb(42, 72, 100),
                                );
                                texto(ui, encabezado.center(), "Grupo".into(), Color32::WHITE);
                                let r = r.on_hover_text("Arrastra para mover el grupo completo");
                                if r.dragged() || r.drag_stopped() {
                                    self.tiempo.marcha = None;
                                    arrastre = Some((primero, canal, r.drag_stopped(), true));
                                }
                                if r.clicked() {
                                    seleccionar =
                                        Some((primero, inicio_grupo, egui::Modifiers::NONE));
                                }
                            }
                        }
                        if r.clicked() {
                            if let Some(id) = id {
                                seleccionar = Some((id, instante, ui.input(|i| i.modifiers)));
                            } else {
                                *indice = tramo.start;
                                destino = doc.en_tiempo(canal, 0);
                            }
                        }
                        if tramo.contains(indice) {
                            ui.painter().vline(
                                celda.left()
                                    + paso * (*indice - tramo.start) as f32 / tramo.len() as f32,
                                fila.y_range(),
                                (2., ACENTO),
                            );
                        }
                    }
                }
            });
        if let Some((id, origen, soltar, grupo)) = arrastre
            && let Some((canal, t, despues, plegado, fila, recorte, x)) = objetivo
        {
            let ocupado = doc.en_tiempo(canal, t).is_some();
            let valido = grupo || !plegado && (canal != origen || ocupado);
            let borde = x + if (grupo || canal != origen) && ocupado && despues {
                paso - 2.
            } else {
                0.
            };
            ui.painter().with_clip_rect(recorte).vline(
                borde,
                fila.y_range(),
                (3., if valido { ACENTO } else { Color32::RED }),
            );
            if valido && soltar {
                if grupo {
                    if !self.editor.mover_grupo(id, canal, t, despues)? {
                        return Ok(());
                    }
                } else if canal == origen {
                    self.editor.mover_fotograma(id, t)?;
                } else {
                    let unico = [id];
                    let seleccion = if self.tiempo.seleccion.contains(&id) {
                        self.tiempo.seleccion.as_slice()
                    } else {
                        &unico
                    };
                    self.editor
                        .mover_entre_canales(id, seleccion, canal, t, despues)?;
                }
                self.actual = id;
                self.tiempo.limpiar();
                return self.restaurar();
            }
        }
        if let Some((id, t, mods)) = seleccionar {
            return self.seleccionar_fotograma(id, t, mods);
        }
        if let Some(id) = destino {
            self.tiempo.seleccion.clear();
            self.tiempo.marcha = None;
            self.actual = id;
            self.tiempo.vacio = true;
        }
        self.navegar(*indice)
    }

    fn anexar(&mut self, duplicar: bool) -> Result<(), Error> {
        self.tiempo.seleccion.clear();
        self.actual = if duplicar {
            self.editor.duplicar_fotograma(self.actual)?
        } else {
            self.editor.crear_fotograma(self.actual)?
        };
        self.restaurar()
    }

    fn crear_en_hueco(&mut self) -> Result<(), Error> {
        self.actual = self
            .editor
            .ocupar_hueco(self.pista(), self.tiempo.posicion)?;
        self.tiempo.limpiar();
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
        let total = doc.duracion_reproduccion();
        let visible = doc.visible(self.pista());
        let eliminar =
            !self.reproduciendo() && (!self.tiempo.vacio || !self.tiempo.seleccion.is_empty());
        let duracion_pista = doc.duracion(self.pista());
        let hay_cupo = doc.contar_fotogramas() < MAX_FOTOGRAMAS;
        let puede_anexar = hay_cupo && duracion_pista < MAX_FOTOGRAMAS;
        let en_hueco = self.tiempo.vacio && self.tiempo.posicion < duracion_pista;
        let ocupar = en_hueco && hay_cupo;
        if !ui.is_enabled() {
            self.tiempo.marcha = None;
        }
        let mut indice = self.tiempo.posicion;
        let mut anexo = None;
        let mut insertar = None;
        let atajo = |tecla| {
            ui.is_enabled()
                && ui.ctx().current_pass_index() == 0
                && !ui.ctx().text_edit_focused()
                && !egui::Popup::is_any_open(ui.ctx())
                && ui.input(|i| i.key_pressed(tecla))
        };
        let modificadores = ui.input(|i| i.modifiers);
        let coma = atajo(egui::Key::Comma);
        let punto = atajo(egui::Key::Period);
        if modificadores.command
            && !modificadores.shift
            && !modificadores.alt
            && !self.reproduciendo()
            && puede_anexar
            && !self.tiempo.vacio
            && (coma || punto)
        {
            insertar = Some(!coma);
        }
        let izquierda = atajo(egui::Key::ArrowLeft) || (modificadores.is_none() && coma);
        let derecha = atajo(egui::Key::ArrowRight) || (modificadores.is_none() && punto);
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
                (
                    regular::PLUS,
                    if en_hueco {
                        "Crear un fotograma en este hueco"
                    } else {
                        "Nuevo fotograma al final"
                    },
                    false,
                ),
                (regular::COPY, "Duplicar al final", true),
            ] {
                if ui
                    .add_enabled(
                        !self.reproduciendo()
                            && if duplicar {
                                puede_anexar && !self.tiempo.vacio
                            } else {
                                ocupar || puede_anexar
                            },
                        egui::Button::new(format!(
                            "{icono} {}",
                            if duplicar {
                                "Duplicar"
                            } else if en_hueco {
                                "Nuevo aquí"
                            } else {
                                "Nuevo"
                            }
                        )),
                    )
                    .on_hover_text(texto)
                    .clicked()
                {
                    anexo = Some(duplicar);
                }
            }
            ui.add_enabled_ui(
                !self.reproduciendo() && puede_anexar && !self.tiempo.vacio,
                |ui| {
                    ui.menu_button("Insertar", |ui| {
                        for (nombre, despues) in
                            [("Insertar antes", false), ("Insertar después", true)]
                        {
                            if ui
                                .button(nombre)
                                .on_hover_text(if despues { "Ctrl+." } else { "Ctrl+," })
                                .clicked()
                            {
                                insertar = Some(despues);
                                ui.close();
                            }
                        }
                    });
                },
            );
            ui.add_enabled(
                !self.reproduciendo(),
                egui::DragValue::new(&mut self.tiempo.fps)
                    .range(1..=120)
                    .suffix(" fps"),
            );
            ui.checkbox(&mut self.tiempo.bucle, "Bucle");
            let cambio = ui
                .checkbox(&mut self.tiempo.cebolla, "Papel cebolla")
                .changed();
            let antes = self.tiempo.alcance_cebolla;
            if self.tiempo.cebolla {
                ui.label("Anteriores");
                ui.add(
                    egui::DragValue::new(&mut self.tiempo.alcance_cebolla.anteriores).range(0..=4),
                );
                ui.label("Futuros");
                ui.add(egui::DragValue::new(&mut self.tiempo.alcance_cebolla.futuros).range(0..=4));
            }
            if cambio || antes != self.tiempo.alcance_cebolla {
                self.invalidar();
            }

            if ui
                .add_enabled(eliminar, egui::Button::new("Eliminar"))
                .clicked()
            {
                self.tiempo.confirmar_borrado = true;
            }
            if self.tiempo.seleccion.len() > 1 {
                ui.label(format!("{} seleccionados", self.tiempo.seleccion.len()));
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
                ui.label("Canal oculto");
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
        if eliminar
            && ui.is_enabled()
            && !ui.ctx().text_edit_focused()
            && ui.input(|i| i.key_pressed(egui::Key::Delete))
        {
            self.tiempo.confirmar_borrado = true;
        }
        if self.tiempo.confirmar_borrado {
            egui::Modal::new(ui.scope_id().with("delete_frames")).show(ui.ctx(), |ui| {
                ui.heading("Eliminar fotogramas");
                let cantidad = self.tiempo.seleccion.len().max(1);
                ui.label(if cantidad == 1 {
                    "¿Eliminar este fotograma?".to_owned()
                } else {
                    format!("¿Eliminar {cantidad} fotogramas seleccionados?")
                });
                if ui.button("Cancelar").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    self.tiempo.confirmar_borrado = false;
                }
                if ui.button("Eliminar").clicked() {
                    self.tiempo.confirmar_borrado = false;
                    self.aviso = self.borrar_seleccion().err();
                }
            });
            return;
        }
        let resultado = if let Some(despues) = insertar {
            self.editor
                .insertar_fotograma(self.actual, despues)
                .and_then(|id| {
                    self.actual = id;
                    self.tiempo.limpiar();
                    self.restaurar()
                })
        } else if anexo == Some(false) && ocupar {
            self.crear_en_hueco()
        } else if let Some(duplicar) = anexo {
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
    fn deshacer_ocupacion_devuelve_el_cabezal_al_hueco() -> Result<(), Error> {
        let mut p = Pintura::crear(&egui::Context::default())?;
        let origen = p.actual;
        p.editor.cambiar_marca(
            origen,
            trazo_core::Marca {
                espacio: 3,
                ..Default::default()
            },
        )?;
        p.navegar(2)?;
        assert!(!p.editable());
        p.crear_en_hueco()?;
        let nuevo = p.actual;
        assert!(p.editable());
        assert_eq!(p.tiempo.posicion, 2);
        p.historial(false);
        assert!(p.tiempo.vacio);
        assert_eq!(p.tiempo.posicion, 2);
        p.historial(true);
        assert_eq!(p.actual, nuevo);
        assert!(p.editable());
        assert_eq!(p.tiempo.posicion, 2);
        Ok(())
    }

    #[test]
    fn insertar_por_atajo_junto_al_cabezal() -> Result<(), Error> {
        let ctx = egui::Context::default();
        let mut p = Pintura::crear(&ctx)?;
        let original = p.actual;
        let tecla = egui::Event::Key {
            key: egui::Key::Comma,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        let datos = egui::RawInput {
            events: vec![
                egui::Event::ModifiersChanged(egui::Modifiers::COMMAND),
                tecla,
            ],
            ..Default::default()
        };
        let mut salida = ctx.run_ui(datos, |ui| p.linea(ui));
        salida.textures_delta.clear();
        assert_eq!(p.editor.documento().contar_fotogramas(), 2);
        assert_ne!(p.actual, original);
        assert_eq!(p.tiempo.posicion, 0);
        p.historial(false);
        assert_eq!(p.actual, original);
        Ok(())
    }

    #[test]
    fn seleccionar_por_rango_y_eliminar_como_una_operacion() -> Result<(), Error> {
        let contexto = egui::Context::default();
        let mut p = Pintura::crear(&contexto)?;
        let a = p.actual;
        p.anexar(false)?;
        let b = p.actual;
        p.anexar(false)?;
        let c = p.actual;
        p.seleccionar_fotograma(a, 0, egui::Modifiers::NONE)?;
        p.seleccionar_fotograma(c, 2, egui::Modifiers::SHIFT)?;
        assert_eq!(p.tiempo.seleccion, [a, b, c]);
        p.seleccionar_fotograma(b, 1, egui::Modifiers::COMMAND)?;
        assert_eq!(p.tiempo.seleccion, [a, c]);
        p.borrar_seleccion()?;
        assert_eq!(p.editor.documento().contar_fotogramas(), 1);
        assert!(p.tiempo.seleccion.is_empty());
        p.historial(false);
        assert_eq!(p.editor.documento().contar_fotogramas(), 3);
        p.historial(true);
        assert_eq!(p.editor.documento().contar_fotogramas(), 1);
        Ok(())
    }

    #[test]
    fn plegar_solo_tiempos_sin_dibujos_visibles_en_otras_pistas() -> Result<(), Error> {
        let contexto = egui::Context::default();
        let mut p = Pintura::crear(&contexto)?;
        let a = p.actual;
        for _ in 0..4 {
            p.anexar(false)?;
            p.editor.cambiar_marca(
                p.actual,
                trazo_core::Marca {
                    unir: true,
                    ..Default::default()
                },
            )?;
        }
        p.actual = p.editor.crear_pista(p.actual)?;
        p.editor.cambiar_marca(
            p.actual,
            trazo_core::Marca {
                pista: 1,
                ..Default::default()
            },
        )?;
        let d = p.editor.documento();
        assert_eq!(super::columnas_plegadas(d, 5, &[a]), [0..1, 1..5]);
        assert_eq!(
            super::columnas_plegadas(d, 5, &[]),
            [0..1, 1..2, 2..3, 3..4, 4..5]
        );
        Ok(())
    }

    #[test]
    fn arrastrar_seleccion_hasta_hueco_de_otro_canal() -> Result<(), Error> {
        let contexto = egui::Context::default();
        let mut p = Pintura::crear(&contexto)?;
        let a = p.actual;
        let b = p.editor.crear_fotograma(a)?;
        p.seleccionar_fotograma(b, 1, egui::Modifiers::SHIFT)?;
        let otra = p.editor.crear_pista(a)?;
        p.editor.cambiar_marca(
            otra,
            trazo_core::Marca {
                pista: 1,
                espacio: 2,
                ..Default::default()
            },
        )?;
        let mut origen = egui::Pos2::ZERO;
        for (x, y, pulsado) in [
            (0., 0., None),
            (120., 85., Some(true)),
            (195., 45., None),
            (195., 45., Some(false)),
        ] {
            let pos = origen + egui::vec2(x, y);
            let mut datos = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800., 220.),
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
            resultado?;
        }
        assert_eq!(p.editor.documento().en_tiempo(1, 1), Some(a));
        assert_eq!(p.editor.documento().en_tiempo(1, 2), Some(b));
        assert_eq!(p.actual, a);
        assert_eq!(p.tiempo.posicion, 1);
        p.historial(false);
        assert_eq!(p.pista(), 0);
        assert_eq!(p.editor.documento().en_tiempo(0, 1), Some(b));
        p.historial(true);
        assert_eq!(p.pista(), 1);
        Ok(())
    }

    #[test]
    fn arrastrar_encabezado_mueve_grupo_completo() -> Result<(), Error> {
        let contexto = egui::Context::default();
        let mut p = Pintura::crear(&contexto)?;
        let a = p.actual;
        let b = p.editor.crear_fotograma(a)?;
        p.editor.cambiar_marca(
            b,
            trazo_core::Marca {
                unir: true,
                ..Default::default()
            },
        )?;
        let otra = p.editor.crear_pista(a)?;
        p.editor.cambiar_marca(
            otra,
            trazo_core::Marca {
                pista: 1,
                espacio: 2,
                ..Default::default()
            },
        )?;
        let mut origen = egui::Pos2::ZERO;
        for (x, y, pulsado) in [
            (0., 0., None),
            (120., 74., Some(true)),
            (195., 45., None),
            (195., 45., Some(false)),
        ] {
            let pos = origen + egui::vec2(x, y);
            let mut datos = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800., 220.),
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
            resultado?;
        }
        assert_eq!(p.editor.documento().en_tiempo(1, 3), Some(a));
        assert_eq!(p.editor.documento().en_tiempo(1, 4), Some(b));
        assert_eq!(p.actual, a);
        assert_eq!(p.tiempo.posicion, 3);
        p.historial(false);
        assert_eq!(p.pista(), 0);
        assert_eq!(p.editor.documento().en_tiempo(0, 1), Some(b));
        p.historial(true);
        assert_eq!(p.pista(), 1);
        Ok(())
    }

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
