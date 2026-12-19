//! @file motion.rs
//! @brief Edición de trayectorias de capa sobre el lienzo.

use egui::{Color32, Pos2, Rect, Sense, Stroke, Ui, vec2};
use trazo_core::{
    AccionCapa, Camino, Error, Interpolacion, MAX_FOTOGRAMAS, MAX_VERTICES_CAMINO, Movimiento,
    RutaLibre,
};

use super::{ALTO, ANCHO, Pintura};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Forma {
    Recta,
    Circulo,
    Cuadro,
    Libre,
}

pub(super) struct Controles {
    inicio: u16,
    fin: u16,
    delta: [i16; 2],
    radio: i16,
    forma: Forma,
    ritmo: Interpolacion,
    guia: bool,
    ancla: [f32; 2],
    arrastrando: bool,
    puntos: Vec<[i16; 2]>,
    limite: bool,
}

impl Default for Controles {
    fn default() -> Self {
        Self {
            inicio: 1,
            fin: 12,
            delta: [80, 0],
            radio: 32,
            forma: Forma::Recta,
            ritmo: Interpolacion::Lineal,
            guia: false,
            ancla: [f32::from(ANCHO) / 2., f32::from(ALTO) / 2.],
            arrastrando: false,
            puntos: Vec::new(),
            limite: false,
        }
    }
}

impl Controles {
    fn movimiento(&self) -> Result<Movimiento, Error> {
        let camino = match self.forma {
            Forma::Circulo => Camino::Circulo(self.radio),
            Forma::Recta => Camino::Recta(self.delta),
            Forma::Cuadro => Camino::Cuadro(self.delta),
            Forma::Libre => Camino::Libre(RutaLibre::crear(&self.puntos)?),
        };
        Movimiento::crear(self.inicio - 1, self.fin - 1, camino, self.ritmo)
    }

    fn cargar(&mut self, m: &Movimiento) {
        let (a, b, camino, ritmo) = m.datos();
        self.inicio = a + 1;
        self.fin = b + 1;
        self.ritmo = ritmo;
        self.forma = match camino {
            Camino::Recta(delta) => {
                self.delta = *delta;
                Forma::Recta
            }
            Camino::Cuadro(delta) => {
                self.delta = *delta;
                Forma::Cuadro
            }
            Camino::Libre(ruta) => {
                self.puntos.clear();
                self.puntos.extend(ruta.puntos());
                self.limite = false;
                Forma::Libre
            }
            Camino::Circulo(radio) => {
                self.radio = *radio;
                Forma::Circulo
            }
        };
    }

    fn agregar_punto(&mut self, p: [i16; 2]) {
        if self.puntos.last() == Some(&p) {
            return;
        }
        if let [.., a, b] = self.puntos.as_mut_slice() {
            let x = i64::from(b[0]) - i64::from(a[0]);
            let y = i64::from(b[1]) - i64::from(a[1]);
            let u = i64::from(p[0]) - i64::from(b[0]);
            let v = i64::from(p[1]) - i64::from(b[1]);
            if x * v == y * u && x * u + y * v > 0 {
                *b = p;
                return;
            }
        }
        if self.puntos.len() == MAX_VERTICES_CAMINO || self.puntos.try_reserve(1).is_err() {
            self.limite = true;
        } else {
            self.puntos.push(p);
        }
    }

    pub(super) fn mostrar(&mut self, ui: &Ui, area: Rect, habilitado: bool) -> bool {
        if !self.guia {
            return false;
        }
        if habilitado {
            let respuesta = ui.interact(area, ui.scope_id().with("motion_guide"), Sense::drag());
            let escala = area.size() / vec2(f32::from(ANCHO), f32::from(ALTO));
            if let Some(pos) = respuesta.interact_pointer_pos() {
                if respuesta.drag_started() {
                    let punto = (pos - respuesta.total_drag_delta().unwrap_or_default() - area.min)
                        / escala;
                    self.ancla = [punto.x, punto.y];
                    self.arrastrando = true;
                    if self.forma == Forma::Libre {
                        self.puntos.clear();
                        self.limite = false;
                        self.agregar_punto([0, 0]);
                    }
                }
                if self.arrastrando {
                    let punto = (pos - area.min) / escala;
                    let d = [punto.x - self.ancla[0], punto.y - self.ancla[1]];
                    if self.forma == Forma::Circulo {
                        let signo = if self.radio < 0 { -1 } else { 1 };
                        self.radio = (d[0].hypot(d[1]).round().clamp(1., 4096.) as i16) * signo;
                    } else {
                        let delta = d.map(|e| e.round().clamp(-4096., 4096.) as i16);
                        if self.forma == Forma::Libre {
                            self.agregar_punto(delta);
                        } else {
                            self.delta = delta;
                        }
                    }
                }
            }
            if respuesta.drag_stopped() {
                self.arrastrando = false;
            }
        }
        true
    }

    pub(super) fn dibujar(&self, ui: &Ui, area: Rect) {
        if !self.guia {
            return;
        }
        let escala = area.size() / vec2(f32::from(ANCHO), f32::from(ALTO));
        let origen: Pos2 = area.min + vec2(self.ancla[0], self.ancla[1]) * escala;
        let pintar = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        let linea = Stroke::new(2., Color32::LIGHT_BLUE);
        if self.forma == Forma::Circulo {
            let radio = f32::from(self.radio.unsigned_abs());
            let mut anterior = origen;
            for i in 1..=32 {
                let (s, c) = (i as f32 * std::f32::consts::TAU / 32.).sin_cos();
                let nuevo = origen + vec2(radio * (1. - c), radio * s) * escala;
                pintar.line_segment([anterior, nuevo], linea);
                anterior = nuevo;
            }
        } else if self.forma == Forma::Libre {
            for &[a, b] in self.puntos.windows(2).filter_map(|p| p.first_chunk::<2>()) {
                let en_pantalla =
                    |[x, y]: [i16; 2]| origen + vec2(f32::from(x), f32::from(y)) * escala;
                pintar.line_segment([en_pantalla(a), en_pantalla(b)], linea);
            }
        } else {
            let [x, y] = self.delta.map(f32::from);
            let extremo = origen + vec2(x, y) * escala;
            if self.forma == Forma::Cuadro {
                let x = Pos2::new(extremo.x, origen.y);
                let y = Pos2::new(origen.x, extremo.y);
                for par in [[origen, x], [x, extremo], [extremo, y], [y, origen]] {
                    pintar.line_segment(par, linea);
                }
            } else {
                pintar.line_segment([origen, extremo], linea);
            }
        }
        pintar.circle_filled(origen, 3., Color32::WHITE);
    }
}

impl Pintura {
    pub(crate) fn panel_movimiento(&mut self, ui: &mut Ui) {
        let Ok(capas) = self.capas() else { return };
        let capa = capas.activa();
        let enlazada = capa.movimiento.clone();
        let editable =
            self.editable() && !capa.bloqueada && !capa.recortar && capa.exposicion.is_none();
        let a = &mut self.movimiento;
        let mut cambio = None;
        ui.collapsing("Trayectoria enlazada", |ui| {
            ui.add_enabled_ui(editable, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut a.forma, Forma::Recta, "Recta");
                    ui.selectable_value(&mut a.forma, Forma::Circulo, "Círculo");
                    ui.selectable_value(&mut a.forma, Forma::Cuadro, "Cuadro");
                    ui.selectable_value(&mut a.forma, Forma::Libre, "Libre");
                    ui.checkbox(&mut a.guia, "Editar en lienzo");
                });
                if a.guia {
                    ui.small("Arrastra para definir el camino.");
                }
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut a.inicio)
                            .range(1..=MAX_FOTOGRAMAS as u16 - 1)
                            .prefix("Desde F"),
                    );
                    ui.add(
                        egui::DragValue::new(&mut a.fin)
                            .range(a.inicio + 1..=MAX_FOTOGRAMAS as u16)
                            .prefix("Hasta F"),
                    );
                });
                if a.forma == Forma::Circulo {
                    ui.add(
                        egui::DragValue::new(&mut a.radio)
                            .range(-4096..=4096)
                            .prefix("Radio "),
                    );
                } else if a.forma == Forma::Libre {
                    ui.small(format!(
                        "{} vértices de {}",
                        a.puntos.len(),
                        MAX_VERTICES_CAMINO
                    ));
                    if a.limite {
                        ui.label("Camino incompleto. Redibuja con menos vértices.");
                    }
                } else {
                    for (valor, etiqueta) in a.delta.iter_mut().zip(["X ", "Y "]) {
                        ui.add(
                            egui::DragValue::new(valor)
                                .range(-4096..=4096)
                                .prefix(etiqueta),
                        );
                    }
                }
                for (ritmo, etiqueta) in [
                    (Interpolacion::Lineal, "Constante"),
                    (Interpolacion::Suave, "Suave"),
                    (Interpolacion::Acelerar, "Acelerar"),
                    (Interpolacion::Frenar, "Frenar"),
                ] {
                    ui.selectable_value(&mut a.ritmo, ritmo, etiqueta);
                }
                let valido = a.fin > a.inicio
                    && match a.forma {
                        Forma::Recta => a.delta != [0, 0],
                        Forma::Cuadro => !a.delta.contains(&0),
                        Forma::Circulo => a.radio != 0,
                        Forma::Libre => a.puntos.len() >= 2 && !a.limite,
                    };
                if ui
                    .add_enabled(valido, egui::Button::new("Enlazar a capa"))
                    .clicked()
                {
                    cambio = Some(a.movimiento().map(Some));
                }
                if let Some(enlazada) = enlazada {
                    if ui.button("Editar enlace").clicked() {
                        a.cargar(&enlazada);
                        a.guia = true;
                    }
                    if ui.button("Quitar enlace").clicked() {
                        cambio = Some(Ok(None));
                    }
                }
            });
        });
        if let Some(cambio) = cambio {
            self.movimiento.guia = false;
            self.aviso = cambio
                .and_then(|cambio| {
                    self.editor
                        .cambiar_capa(self.actual, AccionCapa::Enlazar(cambio))
                })
                .and_then(|_| self.restaurar())
                .err();
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::{Controles, Forma};
    use trazo_core::{Error, MAX_VERTICES_CAMINO};

    #[test]
    fn reducir_colineales_sin_borrar_retroceso_y_acotar_el_arrastre() -> Result<(), Error> {
        let mut a = Controles {
            forma: Forma::Libre,
            ..Controles::default()
        };
        for p in [[0, 0], [0, 0], [1, 0], [3, 0], [2, 0], [2, 2]] {
            a.agregar_punto(p);
        }
        assert_eq!(a.puntos, [[0, 0], [3, 0], [2, 0], [2, 2]]);
        let enlace = a.movimiento()?;
        a.cargar(&enlace);
        assert_eq!(a.movimiento()?, enlace);
        for i in 3..(MAX_VERTICES_CAMINO + 10) {
            a.agregar_punto([i as i16, (i % 2) as i16]);
        }
        assert!(a.limite);
        assert_eq!(a.puntos.len(), MAX_VERTICES_CAMINO);
        Ok(())
    }
}
