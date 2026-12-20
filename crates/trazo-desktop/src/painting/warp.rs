//! @file warp.rs
//! @brief Controles de pose y presentación por triángulos.

use egui::{Color32, Pos2, Rect, TouchPhase, Ui, pos2, vec2};
use trazo_core::{AccionCapa, Deformacion, Error, MAX_FOTOGRAMAS, TipoDeformacion};
use trazo_render::MotorCpu;

use super::{ALTO, ANCHO, HISTORIAL_BYTES, Origen, Pintura, TAMANO};
use crate::icons::iconos::regular;

pub(super) struct Arrastre {
    origen: Origen,
    inicio: Pos2,
    delta: [i16; 2],
    previa: Deformacion,
}

pub(super) struct Controles {
    columnas: u8,
    filas: u8,
    bicubica: bool,
    radio: u16,
    varios: bool,
    desplazamiento: [i16; 2],
    pub(super) seleccion: Vec<usize>,
    pub(super) arrastre: Option<Arrastre>,
}
impl Default for Controles {
    fn default() -> Self {
        Self {
            columnas: 3,
            filas: 3,
            bicubica: false,
            radio: 100,
            varios: false,
            desplazamiento: [0; 2],
            seleccion: Vec::new(),
            arrastre: None,
        }
    }
}

fn escala(area: Rect) -> egui::Vec2 {
    area.size() / vec2(f32::from(ANCHO), f32::from(ALTO))
}
pub(super) fn pantalla(area: Rect, [x, y]: [f32; 2]) -> Pos2 {
    area.min + vec2(x, y) * escala(area)
}

/// @brief Dibuja la pose sobre una textura raster sin copiar sus píxeles.
pub(super) fn presentar_pose(
    ui: &Ui,
    area: Rect,
    textura: egui::TextureId,
    (nx, ny, p): (usize, usize, &[[f32; 2]]),
) {
    let pintar = ui.painter().with_clip_rect(area);
    let mut m = egui::Mesh::with_texture(textura);
    for (k, &punto) in p.iter().enumerate() {
        let x = k % (nx + 1);
        let y = k / (nx + 1);
        let pos = pantalla(area, punto);
        m.vertices.push(egui::epaint::Vertex {
            pos,
            uv: pos2(x as f32 / nx as f32, y as f32 / ny as f32),
            color: Color32::WHITE,
        });
        if x < nx && y < ny {
            let a = k as u32;
            let b = a + nx as u32 + 1;
            m.indices.extend([a, a + 1, b, b + 1, b, a + 1]);
        }
    }
    pintar.add(egui::Shape::mesh(m));
}
impl Pintura {
    pub(super) fn pose(&self) -> Option<&Deformacion> {
        self.malla
            .arrastre
            .as_ref()
            .map(|a| &a.previa)
            .or_else(|| self.capas().ok()?.activa().deformacion.as_ref())
    }

    pub(super) fn usar_malla_gpu(&self) -> bool {
        self.pose().is_some()
            && self
                .editor
                .documento()
                .capas_en_movimiento()
                .next()
                .is_none()
            && !self.tiempo.vacio
            && self.editor.documento().visible(0)
            && !self.tiempo.cebolla
            && self.editor.documento().pistas() == 1
            && self.capas().is_ok_and(|c| {
                let a = c.activa();
                c.lista().len() == 1
                    && a.visible
                    && a.opacidad == 255
                    && a.activa_en_fotograma(self.tiempo.posicion as u32)
            })
    }

    fn aplicar_pose(&mut self, accion: AccionCapa) -> Result<(), Error> {
        self.editor.cambiar_capa(self.actual, accion)?;
        self.restaurar()
    }

    pub(super) fn desplazar_pose(
        &mut self,
        pose: &Deformacion,
        delta: [i16; 2],
    ) -> Result<(), Error> {
        let indices: Vec<_> = (0..pose.cambios().len()).collect();
        self.aplicar_pose(AccionCapa::Deformar(Some(pose.mover(&indices, delta)?)))
    }

    pub(super) fn panel_malla(&mut self, ui: &mut Ui) {
        let Ok(capas) = self.capas() else { return };
        let activa = capas.activa();
        let pose = activa.deformacion.clone();
        if activa.movimiento.is_some() {
            ui.small("Quita el enlace para editar los nodos o rasterizar la pose.");
            return;
        }
        let habilitada = self.editable()
            && !self.en_trazo()
            && activa.visible
            && activa.activa_en_fotograma(self.tiempo.posicion as u32);
        ui.add_enabled_ui(habilitada, |ui| {
            if let Some(p) = pose {
                ui.checkbox(&mut self.malla.varios, "Seleccionar varios nodos");
                let doc = self.editor.documento();
                let pista = doc.marcas()[self.actual.indice()].pista;
                let puede_duplicar = doc.contar_fotogramas() < MAX_FOTOGRAMAS
                    && doc.duracion(pista) < MAX_FOTOGRAMAS;
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            puede_duplicar,
                            egui::Button::new(format!("{} Duplicar pose", regular::COPY)),
                        )
                        .clicked()
                    {
                        self.aviso = self.duplicar_pose().err();
                    }
                    if ui.button("Quitar pose").clicked() {
                        self.aviso = self.aplicar_pose(AccionCapa::Deformar(None)).err();
                    }
                    if ui.button("Rasterizar").clicked() {
                        self.aviso = self
                            .capas()
                            .and_then(|c| {
                                MotorCpu.rasterizar(&c.activa().pixeles, &p, HISTORIAL_BYTES)
                            })
                            .and_then(|c| self.aplicar_pose(AccionCapa::Rasterizar(c)))
                            .err();
                    }
                });
                ui.small("Rasteriza o quita la pose para pintar.");
                ui.horizontal_wrapped(|ui| {
                    for (eje, valor) in ["X", "Y"].into_iter().zip(&mut self.malla.desplazamiento) {
                        ui.label(eje);
                        ui.add(
                            egui::DragValue::new(valor)
                                .range(-16384..=16384)
                                .suffix(" px"),
                        );
                    }
                    if ui.button("Desplazar capa").clicked() {
                        self.aviso = self.desplazar_pose(&p, self.malla.desplazamiento).err();
                        if self.aviso.is_none() {
                            self.malla.desplazamiento = [0; 2];
                        }
                    }
                });
                ui.collapsing("Interpolación", |ui| self.panel_interpolacion(ui));
            } else {
                if ui
                    .button("Crear pose de movimiento")
                    .on_hover_text("Prepara la capa para moverla e interpolar sin editar nodos")
                    .clicked()
                {
                    self.aviso = Deformacion::crear(
                        self.dimensiones,
                        TipoDeformacion::Malla {
                            columnas: 1,
                            filas: 1,
                            bicubica: false,
                        },
                    )
                    .and_then(|p| self.aplicar_pose(AccionCapa::Deformar(Some(p))))
                    .err();
                }
                ui.collapsing("Deformación", |ui| {
                    let m = &mut self.malla;
                    ui.add(egui::Slider::new(&mut m.columnas, 1..=12).text("Columnas"));
                    ui.add(egui::Slider::new(&mut m.filas, 1..=12).text("Filas"));
                    ui.checkbox(&mut m.bicubica, "Bicúbica");
                    ui.add(egui::Slider::new(&mut m.radio, 10..=500).text("Radio curva"));
                    ui.horizontal(|ui| {
                        let tipo = if ui.button(format!("{} Malla", regular::GRID_FOUR)).clicked() {
                            TipoDeformacion::Malla {
                                columnas: self.malla.columnas,
                                filas: self.malla.filas,
                                bicubica: self.malla.bicubica,
                            }
                        } else if ui
                            .button(format!("{} Curva", regular::BEZIER_CURVE))
                            .clicked()
                        {
                            TipoDeformacion::Curva {
                                radio: self.malla.radio,
                            }
                        } else {
                            return;
                        };
                        self.aviso = Deformacion::crear(self.dimensiones, tipo)
                            .and_then(|p| self.aplicar_pose(AccionCapa::Deformar(Some(p))))
                            .err();
                    });
                });
            }
        });
    }

    pub(super) fn mover_nodos(
        &mut self,
        area: Rect,
        origen: Origen,
        fase: TouchPhase,
        pos: Pos2,
        pose: Deformacion,
    ) -> Result<(), Error> {
        if !pos.is_finite() || !area.is_positive() {
            return Err(Error::DatosInvalidos);
        }
        if fase == TouchPhase::Start && !self.en_trazo() {
            let a = self.capas()?.activa();
            if a.bloqueada
                || a.movimiento.is_some()
                || !a.visible
                || !a.activa_en_fotograma(self.tiempo.posicion as u32)
                || !area.contains(pos)
            {
                return Ok(());
            }
            let cercano = pose
                .nodos()
                .enumerate()
                .map(|(i, p)| (i, pantalla(area, p).distance_sq(pos)))
                .filter(|(_, d)| *d <= 100.)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            let seleccion = &mut self.malla.seleccion;
            let Some((indice, _)) = cercano else {
                seleccion.clear();
                return Ok(());
            };
            if !self.malla.varios {
                seleccion.clear()
            }
            if !seleccion.contains(&indice) {
                seleccion.push(indice)
            }
            self.malla.arrastre = Some(Arrastre {
                origen,
                inicio: pos,
                delta: [0; 2],
                previa: pose,
            });
            return Ok(());
        }
        let gpu = self.usar_malla_gpu();
        let Some(a) = self.malla.arrastre.as_mut().filter(|a| a.origen == origen) else {
            return Ok(());
        };
        if fase == TouchPhase::Cancel {
            self.cancelar();
            return Ok(());
        }
        let delta = ((pos - a.inicio) / escala(area)).round();
        let delta = [delta.x as i16, delta.y as i16];
        if fase != TouchPhase::End && delta == a.delta {
            return Ok(());
        }
        let nueva = pose.mover(&self.malla.seleccion, delta)?;
        if nueva
            .nodos()
            .enumerate()
            .filter(|(i, _)| self.malla.seleccion.contains(i))
            .any(|(_, [x, y])| {
                !(0.0..=f32::from(ANCHO)).contains(&x) || !(0.0..=f32::from(ALTO)).contains(&y)
            })
        {
            return Err(Error::FueraDelLienzo);
        }
        if fase == TouchPhase::End {
            self.editor
                .cambiar_capa(self.actual, AccionCapa::Deformar(Some(nueva)))?;
            self.malla.arrastre = None;
            let seleccion = std::mem::take(&mut self.malla.seleccion);
            self.restaurar()?;
            self.malla.seleccion = seleccion;
        } else {
            if !gpu {
                let capa = self.editor.documento().capas(self.actual)?.activa();
                MotorCpu.deformar_en(&capa.pixeles, &nueva, [0, 0], TAMANO, &mut self.previa)?;
                self.invalidar();
            }
            let a = self.malla.arrastre.as_mut().ok_or(Error::DatosInvalidos)?;
            a.previa = nueva;
            a.delta = delta;
        }
        Ok(())
    }

    pub(super) fn dibujar_guia_pose(
        ui: &Ui,
        area: Rect,
        pose: &Deformacion,
        (nx, ny, p): (usize, usize, &[[f32; 2]]),
        seleccion: Option<&[usize]>,
    ) {
        let color = Color32::from_rgb(20, 140, 240);
        let curva = matches!(pose.tipo(), TipoDeformacion::Curva { .. });
        let pintar = ui.painter().with_clip_rect(area);
        for (k, &punto) in p.iter().enumerate() {
            let x = k % (nx + 1);
            let y = k / (nx + 1);
            let pos = pantalla(area, punto);
            if x < nx
                && if curva {
                    y == ny / 2 && (nx / 4..3 * nx / 4).contains(&x)
                } else {
                    y.is_multiple_of(6)
                }
            {
                pintar.line_segment([pos, pantalla(area, p[k + 1])], (1., color));
            }
            if !curva && y < ny && x.is_multiple_of(6) {
                pintar.line_segment([pos, pantalla(area, p[k + nx + 1])], (1., color));
            }
        }
        let radio_ext = if seleccion.is_some() { 5. } else { 3.5 };
        let radio_int = if seleccion.is_some() { 3. } else { 2. };
        for (i, p) in pose.nodos().enumerate() {
            let pos = pantalla(area, p);
            pintar.circle_filled(pos, radio_ext, color);
            pintar.circle_filled(
                pos,
                radio_int,
                if seleccion.is_some_and(|s| s.contains(&i)) {
                    Color32::YELLOW
                } else {
                    Color32::WHITE
                },
            );
        }
    }

    pub(super) fn dibujar_malla(&self, ui: &Ui, area: Rect) {
        let Some(pose) = self.pose() else { return };
        if (!self.editable() && !self.usar_malla_gpu())
            || !self.capas().is_ok_and(|c| {
                c.activa().movimiento.is_none()
                    && c.activa().visible
                    && c.activa().activa_en_fotograma(self.tiempo.posicion as u32)
            })
        {
            return;
        }
        let (nx, ny, p) = pose.rejilla();
        if self.usar_malla_gpu() {
            presentar_pose(ui, area, self.textura.id(), (nx, ny, &p));
        }
        if !self.editable() {
            return;
        }
        Self::dibujar_guia_pose(ui, area, pose, (nx, ny, &p), Some(&self.malla.seleccion));
    }
}

#[cfg(test)]
mod pruebas {
    use super::{
        AccionCapa, Deformacion, Error, Origen, Pintura, Rect, TipoDeformacion, TouchPhase, pos2,
    };
    #[test]
    fn cancelar_y_deshacer_arrastre_multiple() -> Result<(), Error> {
        let mut p = Pintura::crear(&egui::Context::default())?;
        let area = Rect::from_min_max(pos2(0., 0.), pos2(512., 320.));
        let base = Deformacion::crear(p.dimensiones, TipoDeformacion::Curva { radio: 100 })?;
        p.aplicar_pose(AccionCapa::Deformar(Some(base.clone())))?;
        assert!(p.usar_malla_gpu());
        p.malla.varios = true;
        let paso =
            |p: &mut Pintura, fase, x, y| p.procesar(area, Origen::Raton, fase, pos2(x, y), None);
        paso(&mut p, TouchPhase::Start, 128., 160.)?;
        paso(&mut p, TouchPhase::End, 128., 160.)?;
        paso(&mut p, TouchPhase::Start, 256., 160.)?;
        paso(&mut p, TouchPhase::Move, 256., 170.)?;
        assert_eq!(
            p.pose().map(Deformacion::cambios),
            Some([[0, 10], [0, 10], [0, 0]].as_slice())
        );
        p.cancelar();
        assert_eq!(p.pose(), Some(&base));
        p.tiempo.cebolla = true;
        assert!(!p.usar_malla_gpu());
        paso(&mut p, TouchPhase::Start, 256., 160.)?;
        paso(&mut p, TouchPhase::Move, 256., 170.)?;
        assert!(p.pendiente.take().is_some());
        for i in 0..100 {
            paso(&mut p, TouchPhase::Move, 256. + i as f32 / 500., 170.)?;
            assert!(p.pendiente.is_none());
        }
        paso(&mut p, TouchPhase::End, 256., 170.)?;
        assert_ne!(p.pose(), Some(&base));
        p.historial(false);
        assert_eq!(p.pose(), Some(&base));
        Ok(())
    }

    #[test]
    fn arrastrar_nodo_tras_desplazar_pose_fuera_del_borde() -> Result<(), Error> {
        let mut p = Pintura::crear(&egui::Context::default())?;
        let area = Rect::from_min_max(pos2(0., 0.), pos2(512., 320.));
        let base = Deformacion::crear(
            p.dimensiones,
            TipoDeformacion::Malla {
                columnas: 1,
                filas: 1,
                bicubica: false,
            },
        )?;
        p.aplicar_pose(AccionCapa::Deformar(Some(base.clone())))?;
        // Desplaza toda la malla 20 px a la derecha: los nodos derechos salen del lienzo (x = 532).
        p.desplazar_pose(&base, [20, 0])?;
        let paso =
            |p: &mut Pintura, fase, x, y| p.procesar(area, Origen::Raton, fase, pos2(x, y), None);
        // Arrastrar el nodo superior izquierdo (ahora en x = 20, y = 0) dentro del lienzo debe funcionar.
        paso(&mut p, TouchPhase::Start, 20., 0.)?;
        paso(&mut p, TouchPhase::Move, 30., 10.)?;
        paso(&mut p, TouchPhase::End, 30., 10.)?;
        assert_eq!(p.pose().map(|pose| pose.cambios()[0]), Some([30, 10]));
        Ok(())
    }
}
