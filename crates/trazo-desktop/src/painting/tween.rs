//! @file tween.rs
//! @brief Interpolación en la pista activa.

use egui::{Color32, Pos2, Rect, Stroke, pos2, vec2};
use trazo_core::{Deformacion, Error, IdCapa, IdFotograma, Interpolacion, Trayectoria};

use super::Pintura;
use super::warp::{pantalla, presentar_pose};

const MUESTRAS_CURVA: usize = 24;
const MAX_MARCAS_ESPACIADO: usize = 24;
const PASOS_TRAYECTORIA: usize = 8;

pub(super) struct Ajustes {
    destino: usize,
    cantidad: usize,
    progreso: f64,
    curva: Interpolacion,
    trayectoria: Trayectoria,
    trayectorias: bool,
    pub(super) confirmar: bool,
    previa: Option<PreviaPoses>,
}

/// @brief Vista temporal de una capa y sus claves, independiente del documento.
struct PreviaPoses {
    textura: egui::TextureHandle,
    inicio: Deformacion,
    fin: Deformacion,
    vecinos: [Option<Deformacion>; 2],
    curva: Interpolacion,
    trayectoria: Trayectoria,
    cabezal: usize,
    pasos: usize,
}

impl PreviaPoses {
    fn evaluar(&self) -> Result<Deformacion, Error> {
        self.curva.pose_con_trayectoria(
            &self.inicio,
            &self.fin,
            self.cabezal as f64 / self.pasos as f64,
            self.trayectoria,
            self.vecinos[0].as_ref(),
            self.vecinos[1].as_ref(),
        )
    }
}

impl Default for Ajustes {
    fn default() -> Self {
        Self {
            destino: 0,
            cantidad: 3,
            progreso: 0.5,
            curva: Interpolacion::Lineal,
            trayectoria: Trayectoria::Lineal,
            trayectorias: true,
            confirmar: false,
            previa: None,
        }
    }
}

/// @brief Dibuja la curva temporal y la barra de espaciado de los intermedios.
/// @param ui Contexto `egui`.
/// @param curva Curva temporal seleccionada.
/// @param progresos Tiempos normalizados de los dibujos.
/// @param progreso Posición actual del deslizador de vista previa en `[0.0, 1.0]`.
fn dibujar_grafica_curva(
    ui: &mut egui::Ui,
    curva: Interpolacion,
    progresos: impl Iterator<Item = f64>,
    pasos: usize,
    progreso: f64,
) {
    let ancho = ui.available_width().min(192.);
    let (area, _) = ui.allocate_exact_size(vec2(ancho, 68.), egui::Sense::hover());
    let pintar = ui.painter().with_clip_rect(area);
    pintar.rect_filled(area, 3., Color32::from_rgb(24, 27, 32));
    pintar.rect_stroke(
        area,
        3.,
        Stroke::new(1., Color32::from_rgb(55, 62, 74)),
        egui::StrokeKind::Inside,
    );

    let barra = Rect::from_min_max(
        pos2(area.min.x + 8., area.min.y + 6.),
        pos2(area.max.x - 8., area.min.y + 14.),
    );
    let grafico = Rect::from_min_max(
        pos2(area.min.x + 8., area.min.y + 20.),
        pos2(area.max.x - 8., area.max.y - 8.),
    );
    let punto_curva = |u: f64, y: f64| -> Pos2 {
        pos2(
            grafico.min.x + grafico.width() * u as f32,
            grafico.max.y - grafico.height() * y as f32,
        )
    };

    // Línea base de la barra de espaciado y diagonal lineal de referencia.
    let y_barra = barra.center().y;
    pintar.line_segment(
        [pos2(barra.min.x, y_barra), pos2(barra.max.x, y_barra)],
        Stroke::new(1., Color32::from_rgb(70, 78, 92)),
    );
    pintar.line_segment(
        [punto_curva(0., 0.), punto_curva(1., 1.)],
        Stroke::new(1., Color32::from_rgb(56, 62, 72)),
    );

    // Trazo continuo de la curva temporal.
    let mut anterior = punto_curva(0., curva.evaluar(0.).unwrap_or(0.));
    for i in 1..=MUESTRAS_CURVA {
        let u = i as f64 / MUESTRAS_CURVA as f64;
        let actual = punto_curva(u, curva.evaluar(u).unwrap_or(u));
        pintar.line_segment(
            [anterior, actual],
            Stroke::new(1.5, Color32::from_rgb(64, 165, 255)),
        );
        anterior = actual;
    }

    // Marcas de espaciado (spacing chart) y nodos intermedios.
    let salto = pasos.div_ceil(MAX_MARCAS_ESPACIADO).max(1);
    for u in progresos.step_by(salto) {
        let y = curva.evaluar(u).unwrap_or(u);
        let x_barra = barra.min.x + barra.width() * y as f32;
        pintar.line_segment(
            [pos2(x_barra, barra.min.y), pos2(x_barra, barra.max.y)],
            Stroke::new(1.2, Color32::from_rgb(245, 190, 75)),
        );
        pintar.circle_filled(punto_curva(u, y), 2.2, Color32::from_rgb(245, 190, 75));
    }

    // Indicador del progreso actual de vista previa.
    let y_actual = curva.evaluar(progreso).unwrap_or(progreso);
    let x_actual = barra.min.x + barra.width() * y_actual as f32;
    pintar.line_segment(
        [
            pos2(x_actual, barra.min.y - 1.),
            pos2(x_actual, barra.max.y + 1.),
        ],
        Stroke::new(2., Color32::WHITE),
    );
    pintar.circle_filled(punto_curva(progreso, y_actual), 3.2, Color32::WHITE);
}

/// @brief Superpone en la vista previa el recorrido de los nodos que cambian entre extremos.
/// @param ui Contexto `egui`.
/// @param area Rectángulo de la vista previa.
/// @param curva Curva temporal (ritmo).
/// @param trayectoria Camino espacial de los nodos.
/// @param extremos Poses `(inicio, fin)` y vecinas opcionales `(anterior, posterior)`.
fn dibujar_trayectorias(
    ui: &egui::Ui,
    area: Rect,
    curva: Interpolacion,
    trayectoria: Trayectoria,
    (inicio, fin, anterior, posterior): (
        &Deformacion,
        &Deformacion,
        Option<&Deformacion>,
        Option<&Deformacion>,
    ),
) {
    let pasos = if matches!(
        trayectoria,
        Trayectoria::Circular(_) | Trayectoria::Vuelta(_)
    ) {
        PASOS_TRAYECTORIA * 2
    } else {
        PASOS_TRAYECTORIA
    };
    let mut poses = Vec::with_capacity(pasos + 1);
    for paso in 0..=pasos {
        let u = paso as f64 / pasos as f64;
        let Ok(pose) = curva.pose_con_trayectoria(inicio, fin, u, trayectoria, anterior, posterior)
        else {
            return;
        };
        poses.push(pose);
    }
    let pintar = ui.painter().with_clip_rect(area);
    let trazo = Stroke::new(1.2, Color32::from_rgba_unmultiplied(245, 158, 11, 210));
    let color_extremo = Color32::from_rgb(245, 158, 11);
    for (i, inicio) in inicio.cambios().iter().enumerate() {
        if poses.iter().all(|pose| pose.cambios()[i] == *inicio) {
            continue;
        }
        let mut puntos = poses
            .iter()
            .filter_map(|pose| pose.nodos().nth(i).map(|p| pantalla(area, p)));
        let Some(primero) = puntos.next() else {
            continue;
        };
        let mut prev = primero;
        for sig in puntos {
            pintar.line_segment([prev, sig], trazo);
            prev = sig;
        }
        pintar.circle_filled(primero, 2.2, color_extremo);
        pintar.circle_filled(prev, 2.2, color_extremo);
    }
}

/// @brief Extremos ordenados y sus identificadores para evaluar vista previa y vecinos.
struct TramoCompatible<'a> {
    inicio: IdFotograma,
    fin: IdFotograma,
    id_capa: IdCapa,
    pose_inicio: &'a Deformacion,
    pose_fin: &'a Deformacion,
}

impl Pintura {
    /// @brief Devuelve los extremos ordenados y poses compatibles entre `actual` y `destino`.
    /// @param pista Índice de pista activa.
    /// @param actual Posición temporal actual.
    /// @param destino Posición temporal objetivo.
    /// @return `Some(TramoCompatible)` si ambos extremos son compatibles o `None`.
    fn extremos_compatibles(
        &self,
        pista: u8,
        actual: usize,
        destino: usize,
    ) -> Option<TramoCompatible<'_>> {
        if actual == destino {
            return None;
        }
        let doc = self.editor.documento();
        if !doc.visible(pista) {
            return None;
        }
        let capa_a = doc.capas(self.actual).ok()?.activa();
        if !capa_a.visible {
            return None;
        }
        let id_destino = doc.en_tiempo(pista, destino)?;
        let capa_b = doc
            .capas(id_destino)
            .ok()?
            .lista()
            .iter()
            .find(|c| c.id == capa_a.id && c.visible)?;
        let (pa, pb) = (capa_a.deformacion.as_ref()?, capa_b.deformacion.as_ref()?);
        if pa.tipo() != pb.tipo() || pa.dimensiones() != pb.dimensiones() {
            return None;
        }
        let (inicio, fin, pose_inicio, pose_fin) = if actual < destino {
            (self.actual, id_destino, pa, pb)
        } else {
            (id_destino, self.actual, pb, pa)
        };
        Some(TramoCompatible {
            inicio,
            fin,
            id_capa: capa_a.id,
            pose_inicio,
            pose_fin,
        })
    }

    /// @brief Busca el fotograma compatible más próximo en la misma pista.
    /// @param pista Índice de pista activa.
    /// @param actual Posición temporal actual.
    /// @param total Duración total de la pista.
    /// @return Posición temporal compatible o `None`.
    fn buscar_destino_compatible(&self, pista: u8, actual: usize, total: usize) -> Option<usize> {
        (actual + 1..total)
            .chain((0..actual).rev())
            .find(|&t| self.extremos_compatibles(pista, actual, t).is_some())
    }

    /// @brief Duplica el fotograma actual y apunta `destino` a la pose anterior.
    /// @return `Ok(())` o `Error` si se exceden los límites de fotogramas.
    pub(super) fn duplicar_pose(&mut self) -> Result<(), Error> {
        let origen_pos = self.tiempo.posicion;
        let nuevo = self.editor.duplicar_fotograma(self.actual)?;
        self.actual = nuevo;
        self.interpolacion.destino = origen_pos;
        self.interpolacion.confirmar = false;
        self.restaurar()
    }

    fn interpolar(&mut self) -> Result<(), Error> {
        let doc = self.editor.documento();
        let pista = doc.marcas()[self.actual.indice()].pista;
        let a = &self.interpolacion;
        let destino = doc
            .en_tiempo(pista, a.destino)
            .ok_or(Error::PosesIncompatibles)?;
        let inicio = self.editor.interpolar_con_trayectoria(
            self.actual,
            destino,
            a.cantidad,
            a.curva,
            a.trayectoria,
            a.confirmar,
        )?;
        let fin = if self.actual == inicio {
            destino
        } else {
            self.actual
        };
        self.actual = inicio;
        self.interpolacion.destino = self.editor.documento().posicion(fin)?;
        self.tiempo.limpiar();
        self.restaurar()
    }

    /// @brief Abre una vista de la capa si las dos claves comparten el dibujo base.
    fn abrir_previa_poses(&mut self, contexto: &egui::Context) -> Result<(), Error> {
        if self.tiempo.vacio || self.en_trazo() || self.reproduciendo() {
            return Err(Error::PosesIncompatibles);
        }
        let doc = self.editor.documento();
        let canal = doc.marcas()[self.actual.indice()].pista;
        let actual = self.tiempo.posicion;
        let ajustes = &self.interpolacion;
        let tramo = self
            .extremos_compatibles(canal, actual, ajustes.destino)
            .ok_or(Error::PosesIncompatibles)?;
        let capa = doc.capas(self.actual)?.activa();
        let otro = if tramo.inicio == self.actual {
            tramo.fin
        } else {
            tramo.inicio
        };
        let base = doc
            .capas(otro)?
            .lista()
            .iter()
            .find(|c| c.id == tramo.id_capa)
            .ok_or(Error::PosesIncompatibles)?;
        if capa.pixeles != base.pixeles || capa.movimiento.is_some() || base.movimiento.is_some() {
            return Err(Error::PosesIncompatibles);
        }
        let distancia = actual.abs_diff(ajustes.destino);
        let pasos = if distancia == 1 {
            ajustes.cantidad + 1
        } else {
            distancia
        };
        let (anterior, posterior) = if ajustes.trayectoria == Trayectoria::CatmullRom {
            doc.poses_vecinas(
                tramo.inicio,
                tramo.fin,
                tramo.id_capa,
                tramo.pose_inicio.tipo(),
            )
        } else {
            (None, None)
        };
        let datos = self.raster_activo()?;
        let imagen = egui::ColorImage::from_rgba_unmultiplied(super::TAMANO, datos.as_flattened());
        let previa = PreviaPoses {
            textura: contexto.load_texture("pose_preview", imagen, egui::TextureOptions::NEAREST),
            inicio: tramo.pose_inicio.clone(),
            fin: tramo.pose_fin.clone(),
            vecinos: [anterior.cloned(), posterior.cloned()],
            curva: ajustes.curva,
            trayectoria: ajustes.trayectoria,
            cabezal: if actual < ajustes.destino { 0 } else { pasos },
            pasos,
        };
        self.interpolacion.previa = Some(previa);
        Ok(())
    }

    /// @brief Presenta el tramo con un cabezal independiente y libera la textura al cerrar.
    pub(crate) fn mostrar_previa_poses(&mut self, ui: &egui::Ui) -> bool {
        let Some(previa) = &mut self.interpolacion.previa else {
            return false;
        };
        let respuesta = egui::Modal::new(ui.scope_id().with("pose_preview")).show(ui.ctx(), |ui| {
            ui.heading("Vista previa de la capa");
            ui.add(egui::Slider::new(&mut previa.cabezal, 0..=previa.pasos).text("Cabezal"));
            if let Ok(pose) = previa.evaluar() {
                let ancho = ui.available_width().min(super::TAMANO[0] as f32);
                let alto = ancho * super::TAMANO[1] as f32 / super::TAMANO[0] as f32;
                let (area, _) = ui.allocate_exact_size(vec2(ancho, alto), egui::Sense::hover());
                ui.painter().rect_filled(area, 0., Color32::WHITE);
                let (nx, ny, puntos) = pose.rejilla();
                presentar_pose(ui, area, previa.textura.id(), (nx, ny, &puntos));
            } else {
                ui.label(Error::PosesIncompatibles.to_string());
            }
            ui.button("Cerrar").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape))
        });
        if respuesta.inner {
            self.interpolacion.previa = None;
            ui.ctx().request_repaint();
        }
        true
    }

    pub(super) fn panel_interpolacion(&mut self, ui: &mut egui::Ui) {
        let pista = self.editor.documento().marcas()[self.actual.indice()].pista;
        let total = self.editor.documento().duracion(pista);
        if total < 2 {
            ui.small("Duplica el fotograma y mueve sus nodos.");
            return;
        }
        let actual = self.tiempo.posicion;
        if (self.interpolacion.destino == actual || self.interpolacion.destino >= total)
            && let Some(compatible) = self.buscar_destino_compatible(pista, actual, total)
        {
            self.interpolacion.destino = compatible;
            self.interpolacion.confirmar = false;
        }
        let a = &mut self.interpolacion;
        let anterior = (a.destino, a.curva, a.trayectoria);
        a.destino = a.destino.min(total - 1);
        let mut numero = a.destino + 1;
        ui.add(egui::Slider::new(&mut numero, 1..=total).text("Destino F"));
        a.destino = numero - 1;
        let destino = a.destino;
        let mut saltar = false;
        if actual != destino {
            ui.horizontal_wrapped(|ui| {
                ui.small(format!(
                    "Tramo: F{} {} F{}",
                    actual.min(destino) + 1,
                    crate::icons::iconos::regular::ARROW_RIGHT,
                    actual.max(destino) + 1
                ));
                if ui.small_button(format!("Ir a F{}", destino + 1)).clicked() {
                    saltar = true;
                }
            });
        }
        if saltar {
            self.aviso = self.navegar(destino).err();
            return;
        }
        let doc = self.editor.documento();
        let existentes = doc.intermedios(pista, actual, destino);
        let a = &mut self.interpolacion;
        if existentes == 0 {
            ui.add(egui::Slider::new(&mut a.cantidad, 1..=1000).text("Insertar"));
        } else {
            ui.label(format!(
                "{existentes} dibujos intermedios. Se conservan sus píxeles."
            ));
        }
        ui.small("Ritmo");
        ui.horizontal_wrapped(|ui| {
            for (modo, nombre) in [
                (Interpolacion::Lineal, "Lineal"),
                (Interpolacion::Suave, "Suave"),
                (Interpolacion::Acelerar, "Acelerar"),
                (Interpolacion::Frenar, "Frenar"),
            ] {
                ui.selectable_value(&mut a.curva, modo, nombre);
            }
            if ui
                .selectable_label(matches!(a.curva, Interpolacion::Bezier(..)), "Bézier")
                .clicked()
            {
                a.curva = Interpolacion::Bezier(20, 80);
            }
        });
        if let Interpolacion::Bezier(x, y) = &mut a.curva {
            ui.add(egui::Slider::new(x, 0..=100).text("Entrada %"));
            ui.add(egui::Slider::new(y, 0..=100).text("Salida %"));
        }
        ui.small("Trayectoria");
        ui.horizontal_wrapped(|ui| {
            for (camino, nombre) in [
                (Trayectoria::Lineal, "Recta"),
                (Trayectoria::Giro, "Giro"),
                (Trayectoria::CatmullRom, "Spline"),
            ] {
                ui.selectable_value(&mut a.trayectoria, camino, nombre);
            }
            if ui
                .selectable_label(
                    matches!(a.trayectoria, Trayectoria::Circular(_)),
                    "Circular",
                )
                .clicked()
                && !matches!(a.trayectoria, Trayectoria::Circular(_))
            {
                a.trayectoria = Trayectoria::Circular(90);
            }
        });
        if ui
            .selectable_label(
                matches!(a.trayectoria, Trayectoria::Vuelta(_)),
                "Vuelta completa",
            )
            .clicked()
        {
            a.trayectoria = Trayectoria::Vuelta(32);
        }
        if let Trayectoria::Vuelta(radio) = &mut a.trayectoria {
            ui.add(
                egui::DragValue::new(radio)
                    .range(-4096..=4096)
                    .prefix("Radio ")
                    .suffix(" px"),
            );
            ui.small("Duplica la misma pose para cerrar el círculo. El signo invierte el sentido.");
        }
        if let Trayectoria::Circular(grados) = &mut a.trayectoria {
            ui.add(egui::Slider::new(grados, -270..=270).text("Ángulo del arco °"))
                .on_hover_text("Cambia el signo para invertir el lado. Cero produce una recta.");
        }
        if anterior != (a.destino, a.curva, a.trayectoria) {
            a.confirmar = false;
        }
        let pasos = if existentes == 0 {
            a.cantidad
        } else {
            existentes
        };
        let curva = a.curva;
        let trayectoria = a.trayectoria;
        let progreso = a.progreso;
        let confirmar = a.confirmar;
        let progresos = doc.progresos_intermedios(pista, actual, destino, a.cantidad);
        dibujar_grafica_curva(ui, curva, progresos, pasos, progreso);
        let extremos = if actual != destino {
            ui.add(
                egui::Slider::new(&mut self.interpolacion.progreso, 0.0..=1.0).text("Vista previa"),
            );
            ui.checkbox(&mut self.interpolacion.trayectorias, "Mostrar trayectorias");
            self.extremos_compatibles(pista, actual, destino).map(|t| {
                let (ant, pos) = if trayectoria == Trayectoria::CatmullRom {
                    self.editor.documento().poses_vecinas(
                        t.inicio,
                        t.fin,
                        t.id_capa,
                        t.pose_inicio.tipo(),
                    )
                } else {
                    (None, None)
                };
                (
                    t.pose_inicio.clone(),
                    t.pose_fin.clone(),
                    ant.cloned(),
                    pos.cloned(),
                )
            })
        } else {
            None
        };
        let pose_previa = extremos.as_ref().and_then(|(p, q, ant, pos)| {
            curva
                .pose_con_trayectoria(
                    p,
                    q,
                    self.interpolacion.progreso,
                    trayectoria,
                    ant.as_ref(),
                    pos.as_ref(),
                )
                .ok()
        });
        if actual != destino {
            if let (Some((p, q, ant, pos)), Some(pose)) = (&extremos, &pose_previa) {
                let ancho = ui.available_width().min(192.);
                let (area, _) = ui.allocate_exact_size(
                    egui::vec2(ancho, ancho * super::ALTO as f32 / super::ANCHO as f32),
                    egui::Sense::hover(),
                );
                ui.painter().rect_filled(area, 0., egui::Color32::WHITE);
                let (nx, ny, puntos) = pose.rejilla();
                if self.usar_malla_gpu() {
                    presentar_pose(ui, area, self.textura.id(), (nx, ny, &puntos));
                } else {
                    Self::dibujar_guia_pose(ui, area, pose, (nx, ny, &puntos), None);
                }
                if self.interpolacion.trayectorias {
                    dibujar_trayectorias(
                        ui,
                        area,
                        curva,
                        trayectoria,
                        (p, q, ant.as_ref(), pos.as_ref()),
                    );
                }
            } else if self.editor.documento().en_tiempo(pista, destino).is_none() {
                ui.small("El destino es un espacio vacío.");
            } else {
                ui.small("Revisa la pose de destino.");
            }
        }
        if ui
            .add_enabled(
                pose_previa.is_some(),
                egui::Button::new("Previsualizar tramo"),
            )
            .on_hover_text("Ambas poses deben compartir el mismo dibujo.")
            .clicked()
        {
            self.aviso = self.abrir_previa_poses(ui.ctx()).err();
        }
        if confirmar && ui.button("Cancelar").clicked() {
            self.interpolacion.confirmar = false;
            self.aviso = None;
            return;
        }
        let texto = if confirmar {
            "Reemplazar poses intermedias"
        } else {
            "Interpolar"
        };
        if ui
            .add_enabled(pose_previa.is_some(), egui::Button::new(texto))
            .clicked()
        {
            self.aviso = self.interpolar().err();
            self.interpolacion.confirmar = self.aviso == Some(Error::ConfirmacionNecesaria);
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::Pintura;
    use trazo_core::{AccionCapa, Deformacion, Error, TipoDeformacion};

    #[test]
    fn recorrer_mil_posiciones_con_dos_claves_y_una_textura() -> Result<(), Error> {
        use trazo_core::Marca;

        let contexto = egui::Context::default();
        let mut p = Pintura::crear(&contexto)?;
        let inicio = p.actual;
        p.editor.trazar(inicio, [(256, 160, [70, 30, 20, 255])])?;
        let a = Deformacion::crear(
            p.dimensiones,
            TipoDeformacion::Malla {
                columnas: 2,
                filas: 2,
                bicubica: false,
            },
        )?;
        let b = a.mover(&[4], [20, -30])?;
        p.editor
            .cambiar_capa(inicio, AccionCapa::Deformar(Some(a.clone())))?;
        let fin = p.editor.duplicar_fotograma(inicio)?;
        p.editor
            .cambiar_capa(fin, AccionCapa::Deformar(Some(b.clone())))?;
        p.editor.cambiar_marca(
            inicio,
            Marca {
                espacio: 999,
                ..Marca::default()
            },
        )?;
        p.interpolacion.destino = 1000;
        let original = p.capturar()?;
        let deshacer = p.editor.destino_historial(false);

        p.abrir_previa_poses(&contexto)?;
        let vista = p
            .interpolacion
            .previa
            .as_mut()
            .ok_or(Error::DatosInvalidos)?;
        assert_eq!(vista.pasos, 1000);
        assert_eq!(vista.textura.byte_size(), 640 * 1024);
        assert!(vista.evaluar()? == a);
        for t in 1..1000 {
            vista.cabezal = t;
            let pose = vista.evaluar()?;
            for (i, &delta) in pose.cambios().iter().enumerate() {
                if i != 4 {
                    assert_eq!(delta, [0, 0]);
                }
            }
            if t == 500 {
                assert_eq!(pose.cambios()[4], [10, -15]);
            }
        }
        vista.cabezal = 1000;
        assert!(vista.evaluar()? == b);
        let id = vista.textura.id();
        for paso in 0..3 {
            if paso == 1 {
                p.interpolacion
                    .previa
                    .as_mut()
                    .ok_or(Error::DatosInvalidos)?
                    .cabezal = 500;
            }
            let mut entrada = egui::RawInput::default();
            if paso == 2 {
                entrada.events.push(egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let mut salida = contexto.run_ui(entrada, |ui| {
                assert!(p.mostrar_previa_poses(ui));
            });
            let carga = salida.textures_delta.set.contains_key(&id);
            let liberada = salida.textures_delta.free.contains(&id);
            salida.textures_delta.clear();
            assert_eq!(carga, paso == 0);
            assert_eq!(liberada, paso == 2);
            if paso == 1 {
                let formas = contexto.tessellate(salida.shapes, salida.pixels_per_point);
                assert!(formas.iter().any(|f| matches!(&f.primitive,
                    egui::epaint::Primitive::Mesh(m) if m.texture_id == id && m.vertices.len() == 13 * 13
                )));
            }
        }
        assert!(p.interpolacion.previa.is_none());
        assert!(p.capturar()? == original);
        assert_eq!(p.editor.documento().contar_fotogramas(), 2);
        assert_eq!(p.editor.destino_historial(false), deshacer);

        p.editor.cambiar_capa(fin, AccionCapa::Deformar(None))?;
        p.editor.trazar(fin, [(0, 0, [80, 40, 10, 255])])?;
        p.editor.cambiar_capa(fin, AccionCapa::Deformar(Some(b)))?;
        assert_eq!(
            p.abrir_previa_poses(&contexto),
            Err(Error::PosesIncompatibles)
        );
        assert!(p.interpolacion.previa.is_none());
        Ok(())
    }

    #[test]
    fn generar_movimiento_circular_con_dos_poses_sin_mover_nodos() -> Result<(), Error> {
        let mut p = Pintura::crear(&egui::Context::default())?;
        let inicio = p.actual;
        let a = Deformacion::crear(
            p.dimensiones,
            TipoDeformacion::Malla {
                columnas: 1,
                filas: 1,
                bicubica: false,
            },
        )?;
        p.editor
            .cambiar_capa(inicio, AccionCapa::Deformar(Some(a.clone())))?;
        p.duplicar_pose()?;
        let fin = p.actual;
        p.desplazar_pose(&a, [20, 0])?;
        p.interpolacion.cantidad = 1;
        p.interpolacion.trayectoria = trazo_core::Trayectoria::Circular(180);
        p.interpolar()?;
        let comparar = |p: &Pintura| -> Result<(), Error> {
            let doc = p.editor.documento();
            let medio = doc.en_tiempo(0, 1).ok_or(Error::DatosInvalidos)?;
            let pose = doc
                .capas(medio)?
                .activa()
                .deformacion
                .as_ref()
                .ok_or(Error::DatosInvalidos)?;
            assert_eq!(pose.cambios(), &[[10, -10]; 4]);
            Ok(())
        };
        comparar(&p)?;
        p.historial(false);
        assert_eq!(p.editor.documento().posicion(fin)?, 1);
        p.historial(true);
        comparar(&p)?;
        Ok(())
    }

    #[test]
    fn interpolar_desde_el_final_y_restaurar_cabezal() -> Result<(), Error> {
        let contexto = egui::Context::default();
        let mut p = Pintura::crear(&contexto)?;
        let inicio = p.actual;
        let pose = Deformacion::crear(p.dimensiones, TipoDeformacion::Curva { radio: 100 })?;
        p.editor
            .cambiar_capa(inicio, AccionCapa::Deformar(Some(pose.clone())))?;
        let fin = p.editor.duplicar_fotograma(inicio)?;
        p.editor
            .cambiar_capa(fin, AccionCapa::Deformar(Some(pose.mover(&[1], [0, 20])?)))?;
        p.actual = fin;
        p.restaurar()?;
        p.actualizar();
        let mut salida = contexto.run_ui(egui::RawInput::default(), |ui| p.panel_interpolacion(ui));
        salida.textures_delta.clear();
        let formas = contexto.tessellate(salida.shapes, salida.pixels_per_point);
        assert!(formas.iter().any(|f|matches!(&f.primitive,egui::epaint::Primitive::Mesh(m) if m.texture_id==p.textura.id() && m.vertices.len()==65*49)));
        p.interpolar()?;
        assert_eq!(p.actual, inicio);
        assert_eq!(p.interpolacion.destino, 4);
        assert_eq!(p.editor.documento().posicion(fin)?, 4);
        p.historial(false);
        assert_eq!(p.editor.documento().posicion(fin)?, 1);
        p.historial(true);
        assert_eq!(p.editor.documento().posicion(fin)?, 4);
        Ok(())
    }

    #[test]
    fn autoseleccionar_destino_y_mostrar_previa_con_cebolla_y_varias_capas() -> Result<(), Error> {
        let contexto = egui::Context::default();
        let mut p = Pintura::crear(&contexto)?;
        let inicio = p.actual;
        let pose = Deformacion::crear(p.dimensiones, TipoDeformacion::Curva { radio: 100 })?;
        p.editor
            .cambiar_capa(inicio, AccionCapa::Deformar(Some(pose.clone())))?;
        let fin = p.editor.duplicar_fotograma(inicio)?;
        p.editor
            .cambiar_capa(fin, AccionCapa::Deformar(Some(pose.mover(&[1], [0, 20])?)))?;
        // Añadir segunda capa en destino para verificar que la búsqueda usa IdCapa y no solo activa().
        p.editor.cambiar_capa(fin, AccionCapa::Crear)?;
        p.tiempo.cebolla = true;
        p.restaurar()?;
        assert!(!p.usar_malla_gpu());
        assert_eq!(p.tiempo.posicion, 0);
        assert_eq!(p.interpolacion.destino, 0);
        let mut salida = contexto.run_ui(egui::RawInput::default(), |ui| p.panel_interpolacion(ui));
        salida.textures_delta.clear();
        assert_eq!(p.interpolacion.destino, 1);
        assert!(p.extremos_compatibles(0, 0, 1).is_some());
        let formas = contexto.tessellate(salida.shapes, salida.pixels_per_point);
        assert!(formas.iter().any(|f| {
            matches!(&f.primitive, egui::epaint::Primitive::Mesh(m) if !m.vertices.is_empty())
        }));
        p.interpolar()?;
        assert_eq!(p.actual, inicio);
        assert_eq!(p.interpolacion.destino, 4);
        Ok(())
    }

    #[test]
    fn duplicar_pose_prepara_destino_y_dibuja_curva_y_trayectorias() -> Result<(), Error> {
        let contexto = egui::Context::default();
        let mut p = Pintura::crear(&contexto)?;
        let inicio = p.actual;
        let pose = Deformacion::crear(p.dimensiones, TipoDeformacion::Curva { radio: 100 })?;
        p.editor
            .cambiar_capa(inicio, AccionCapa::Deformar(Some(pose.clone())))?;
        p.restaurar()?;
        p.duplicar_pose()?;
        assert_eq!(p.tiempo.posicion, 1);
        assert_eq!(p.interpolacion.destino, 0);
        let copia = p.actual;
        p.editor.cambiar_capa(
            copia,
            AccionCapa::Deformar(Some(pose.mover(&[1], [0, 30])?)),
        )?;
        p.restaurar()?;
        let mut salida = contexto.run_ui(egui::RawInput::default(), |ui| p.panel_interpolacion(ui));
        salida.textures_delta.clear();
        assert!(p.interpolacion.trayectorias);
        p.interpolar()?;
        assert_eq!(p.actual, inicio);
        assert_eq!(p.interpolacion.destino, 4);
        Ok(())
    }
}
