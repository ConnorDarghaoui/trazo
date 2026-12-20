//! @file editing.rs
//! @brief Herramientas, selecciones, recortes y reglas del lienzo.

use egui::{Rect, TouchPhase};
use trazo_core::{Error, Mascara, Punto, Recorte, Regla};
use trazo_render::MotorCpu;

use super::{ALTO, ANCHO, Origen, Pintura};

/// @brief Herramienta activa en el editor del lienzo.
#[derive(Default, Clone, Copy, PartialEq)]
pub(super) enum Util {
    #[default]
    Pincel,
    Borrador,
    Difuminar,
    Rectangulo,
    Lazo,
    Relleno,
    Gotero,
    Pegar,
    Mover,
    Perspectiva,
    Circular,
    Paralela,
}

/// @brief Estado temporal de selección, portapapeles, transformación y regla activa.
pub(super) struct Edicion {
    pub(super) util: Util,
    pub(super) mascara: Option<Mascara>,
    pub(super) regla: Option<Regla>,
    pub(super) origen: Option<Origen>,
    ruta: Vec<Punto>,
    contorno: Vec<Punto>,
    guia: Vec<Punto>,
    copia: Option<Recorte>,
    escala: u16,
    angulo: i16,
}

impl Default for Edicion {
    fn default() -> Self {
        Self {
            util: Util::Pincel,
            mascara: None,
            regla: None,
            origen: None,
            ruta: Vec::new(),
            contorno: Vec::new(),
            guia: Vec::new(),
            copia: None,
            escala: 100,
            angulo: 0,
        }
    }
}

impl Edicion {
    /// @brief Elimina la máscara de selección y su contorno visible.
    pub(super) fn deseleccionar(&mut self) {
        self.mascara = None;
        self.contorno.clear();
    }

    /// @brief Dibuja sobre el lienzo las guías de selección, trazo de lazo y regla activa.
    /// @param ui Contexto `egui`.
    /// @param area Rectángulo del lienzo en coordenadas de pantalla.
    pub(super) fn dibujar(&self, ui: &egui::Ui, area: Rect) {
        let posicion = |(x, y): Punto| {
            area.min
                + area.size()
                    * egui::vec2(
                        (x as f32 + 0.5) / f32::from(ANCHO),
                        (y as f32 + 0.5) / f32::from(ALTO),
                    )
        };
        let pintor = ui.painter().with_clip_rect(area);
        for (ruta, color, rectangulo) in [
            (&self.contorno, egui::Color32::LIGHT_BLUE, true),
            (
                &self.ruta,
                egui::Color32::YELLOW,
                self.util == Util::Rectangulo,
            ),
            (&self.guia, egui::Color32::LIGHT_GREEN, false),
        ] {
            let linea = egui::Stroke::new(1.5, color);
            if let &[a, b] = ruta.as_slice()
                && rectangulo
            {
                pintor.rect_stroke(
                    Rect::from_two_pos(posicion(a), posicion(b)).expand(0.5),
                    0.,
                    linea,
                    egui::StrokeKind::Inside,
                );
            } else {
                for par in ruta.windows(2) {
                    pintor.line_segment([posicion(par[0]), posicion(par[1])], linea);
                }
                if let Some(&p) = ruta.first() {
                    pintor.circle_filled(posicion(p), 3., color);
                }
            }
        }
        if let Some(Regla::Circular(p)) = self.regla
            && let Some(&q) = self.guia.last()
        {
            pintor.circle_stroke(
                posicion(p),
                posicion(p).distance(posicion(q)),
                (1., egui::Color32::LIGHT_GREEN),
            );
        }
    }
    /// @brief Cancela el gesto de herramienta en curso limpiando la ruta temporal.
    pub(super) fn cancelar(&mut self) {
        self.ruta.clear();
        self.origen = None;
    }
}

impl Pintura {
    /// @brief Extrae un recorte de la selección activa o de toda la capa si no hay máscara.
    /// @return `Recorte` listo para copiar o transformar, o `Error`.
    fn recortar(&self) -> Result<Recorte, Error> {
        if self.capas()?.activa().deformacion.is_some() {
            return Err(Error::CapaInvalida);
        }
        let datos = self.raster_activo()?;
        if let Some(m) = &self.edicion.mascara {
            return m.copiar(&datos);
        }
        self.todo()?.copiar(&datos)
    }

    /// @brief Construye una máscara rectangular que cubre todo el lienzo.
    /// @return `Mascara` completa o `Error`.
    fn todo(&self) -> Result<Mascara, Error> {
        Mascara::seleccionar(
            self.dimensiones,
            &[(0, 0), (u32::from(ANCHO - 1), u32::from(ALTO - 1))],
        )
    }

    /// @brief Copia la selección (o capa completa) al portapapeles interno y opcionalmente la borra.
    /// @param cortar `true` para limpiar la región original como un paso de historial.
    /// @return `Ok(())` o `Error`.
    pub(super) fn copiar(&mut self, cortar: bool) -> Result<(), Error> {
        let copia = self.recortar()?;
        if cortar {
            let id = self.actual;
            self.editor.trazar(
                id,
                copia
                    .transformar(None, 1., 0.)?
                    .map(|(x, y, _)| (x, y, [0; 4])),
            )?;
            self.restaurar()?;
        }
        self.edicion.copia = Some(copia);
        Ok(())
    }

    /// @brief Aplica escala y giro sobre la selección o capa en un solo paso reversible.
    /// @return `Ok(())` o `Error::DatosInvalidos` si el resultado queda vacío.
    fn transformar(&mut self) -> Result<(), Error> {
        let recorte = self.recortar()?;
        let limpiar = recorte
            .transformar(None, 1., 0.)?
            .map(|(x, y, _)| (x, y, [0; 4]));
        let mut destino = recorte
            .transformar(
                None,
                f64::from(self.edicion.escala) / 100.,
                f64::from(self.edicion.angulo),
            )?
            .filter(|(_, _, pixel)| pixel[3] != 0)
            .peekable();
        if destino.peek().is_none() {
            return Err(Error::DatosInvalidos);
        }
        let id = self.actual;
        self.editor.trazar(id, limpiar.chain(destino))?;
        self.edicion.deseleccionar();
        self.restaurar()
    }

    /// @brief Pega el recorte del portapapeles interno en `centro` o en su posición original.
    /// @param centro Punto opcional de destino en píxeles.
    /// @return `Ok(())` o `Error`.
    pub(super) fn pegar(&mut self, centro: Option<Punto>) -> Result<(), Error> {
        let Some(copia) = &self.edicion.copia else {
            return Ok(());
        };
        let id = self.actual;
        self.editor.trazar(
            id,
            copia
                .transformar(centro, 1., 0.)?
                .filter(|(_, _, p)| p[3] != 0),
        )?;
        self.edicion.deseleccionar();
        self.restaurar()
    }

    /// @brief Traslada la selección o capa con un solo paso reversible.
    fn mover(&mut self, origen: Punto, destino: Punto) -> Result<(), Error> {
        if origen == destino {
            return Ok(());
        }
        let capa = self.capas()?.activa();
        if !capa.visible
            || capa.deformacion.is_some()
            || !capa.activa_en_fotograma(self.tiempo.posicion as u32)
        {
            return Err(Error::CapaInvalida);
        }
        let datos = self.raster_activo()?;
        let (ancho, alto) = (u32::from(ANCHO), u32::from(ALTO));
        let dx = i64::from(destino.0) - i64::from(origen.0);
        let dy = i64::from(destino.1) - i64::from(origen.1);
        let trasladar = |v, delta, limite| {
            u32::try_from(i64::from(v) + delta)
                .ok()
                .filter(|&n| n < limite)
        };
        let seleccionada = |p| self.edicion.mascara.as_ref().is_none_or(|m| m.contiene(p));
        let elegidos = || {
            (0..alto)
                .flat_map(|y| (0..ancho).map(move |x| (x, y)))
                .filter(|&p| seleccionada(p))
        };
        let leer = |(x, y): (u32, u32)| datos[(y * ancho + x) as usize];
        let limpiar = elegidos()
            .filter(|&p| leer(p) != [0; 4])
            .map(|(x, y)| (x, y, [0; 4]));
        let colocar = elegidos().filter_map(|p| {
            let tinta = leer(p);
            if tinta[3] == 0 {
                return None;
            }
            let q = (trasladar(p.0, dx, ancho)?, trasladar(p.1, dy, alto)?);
            let fondo = if seleccionada(q) { [0; 4] } else { leer(q) };
            Some((q.0, q.1, trazo_render::superponer_pixel(fondo, tinta)))
        });
        if self.editor.trazar(self.actual, limpiar.chain(colocar))? {
            self.edicion.deseleccionar();
            self.restaurar()?;
        }
        Ok(())
    }

    /// @brief Ejecuta la herramienta no pictórica al soltar el puntero sobre `ruta`.
    /// @param ruta Puntos capturados durante el gesto.
    /// @return `Ok(())` o `Error`.
    fn aplicar_util(&mut self, mut ruta: Vec<Punto>) -> Result<(), Error> {
        let a = *ruta.first().ok_or(Error::DatosInvalidos)?;
        let b = *ruta.last().ok_or(Error::DatosInvalidos)?;
        let id = self.actual;
        let e = &mut self.edicion;
        match e.util {
            Util::Rectangulo | Util::Lazo => {
                if e.util == Util::Lazo && ruta.len() < 3 {
                    return Err(Error::DatosInvalidos);
                }
                e.mascara = Some(Mascara::seleccionar(self.dimensiones, &ruta)?);
                if e.util == Util::Lazo {
                    ruta.push(a);
                }
                e.contorno = ruta;
                e.util = Util::Pincel;
            }
            Util::Relleno => {
                if e.mascara.as_ref().is_some_and(|m| !m.contiene(b)) {
                    return Ok(());
                }
                let datos = self.raster_activo()?;
                let region =
                    Mascara::region(self.dimensiones, &datos, b, self.edicion.mascara.as_ref())?;
                drop(datos);
                let [r, g, b] = self.color;
                self.editor
                    .trazar(id, region.puntos().map(|(x, y)| (x, y, [r, g, b, 255])))?;
                self.restaurar()?;
            }
            Util::Gotero => {
                let [r, g, b, alfa] = MotorCpu.componer_pistas(
                    self.editor.documento(),
                    self.tiempo.posicion,
                    None,
                    [b.0 as usize, b.1 as usize],
                    [1, 1],
                )?[0];
                if alfa != 0 {
                    self.color = [r, g, b];
                }
            }
            Util::Pegar => self.pegar(Some(b))?,
            Util::Mover => self.mover(a, b)?,
            Util::Pincel | Util::Borrador | Util::Difuminar => return Err(Error::DatosInvalidos),
            util => {
                e.regla = Some(match util {
                    Util::Circular => Regla::Circular(a),
                    Util::Perspectiva => Regla::Perspectiva(a),
                    Util::Paralela if a != b => Regla::Paralela(a, b),
                    _ => return Err(Error::DatosInvalidos),
                });
                e.guia = ruta;
                e.util = Util::Pincel;
            }
        }
        Ok(())
    }

    /// @brief Gestiona el ciclo de vida de un gesto de selección, relleno, gotero, pegado o regla.
    /// @param origen Dispositivo emisor del gesto.
    /// @param fase Fase del evento (`Start`, `Move`, `End`, `Cancel`).
    /// @param punto Coordenada de píxel o `None` si salió del lienzo.
    /// @return `Ok(())` o `Error`.
    pub(super) fn editar(
        &mut self,
        origen: Origen,
        fase: TouchPhase,
        punto: Option<Punto>,
    ) -> Result<(), Error> {
        let e = &mut self.edicion;
        if fase == TouchPhase::Start
            && e.origen.is_none()
            && let Some(p) = punto
        {
            if e.util == Util::Mover && e.mascara.as_ref().is_some_and(|m| !m.contiene(p)) {
                return Ok(());
            }
            e.origen = Some(origen);
            e.ruta = if e.util == Util::Lazo {
                vec![p]
            } else {
                vec![p, p]
            };
            self.aviso = None;
        }
        if e.origen != Some(origen) {
            return Ok(());
        }
        if fase == TouchPhase::Cancel {
            e.cancelar();
            return Ok(());
        }
        if let Some(p) = punto {
            if e.util == Util::Lazo {
                if e.ruta.last() != Some(&p) {
                    if e.ruta.len() >= 4096 {
                        return Err(Error::DatosInvalidos);
                    }
                    e.ruta.push(p);
                }
            } else {
                e.ruta[1] = p;
            }
        }
        if fase == TouchPhase::End {
            e.origen = None;
            let ruta = std::mem::take(&mut e.ruta);
            if punto.is_some() {
                self.aplicar_util(ruta)?;
            }
        }
        Ok(())
    }

    /// @brief Dibuja los controles de portapapeles, transformación, memoria y reglas.
    /// @param ui Contexto `egui`.
    pub(super) fn opciones(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for (nombre, cortar) in [("Copiar", false), ("Cortar", true)] {
                if ui.button(nombre).clicked() {
                    self.aviso = self.copiar(cortar).err();
                }
            }
            if ui
                .add_enabled(
                    self.edicion.copia.is_some(),
                    egui::Button::new("Pegar aquí"),
                )
                .on_hover_text("Pulsa en el lienzo para colocar la copia")
                .clicked()
            {
                self.edicion.util = Util::Pegar;
            }
            if ui.button("Deseleccionar").clicked() {
                self.edicion.deseleccionar();
            }
        });
        ui.collapsing("Transformar", |ui| {
            ui.label(if self.edicion.mascara.is_some() {
                "Selección activa"
            } else {
                "Capa completa"
            });
            ui.small("Se recorta en los bordes del lienzo.");
            ui.add(egui::Slider::new(&mut self.edicion.escala, 1..=400).text("Escala %"));
            ui.add(egui::Slider::new(&mut self.edicion.angulo, -180..=180).text("Giro °"));
            if ui.button("Aplicar").clicked() {
                self.aviso = self.transformar().err();
            }
        });
        ui.collapsing("Memoria", |ui| {
            let mascara = self
                .edicion
                .mascara
                .as_ref()
                .map_or(0, Mascara::memoria_bytes);
            let copia = self
                .edicion
                .copia
                .as_ref()
                .map_or(0, Recorte::memoria_bytes);
            ui.label(format!(
                "Máscara {} KiB · Copia {} KiB",
                mascara.div_ceil(1024),
                copia.div_ceil(1024)
            ));
            ui.label(format!(
                "Historial {} KiB",
                self.editor.memoria_bytes().div_ceil(1024)
            ));
            if ui.button("Vaciar portapapeles").clicked() {
                self.edicion.copia = None;
                if self.edicion.util == Util::Pegar {
                    self.edicion.util = Util::Pincel;
                }
            }
        });
        ui.collapsing("Reglas", |ui| {
            ui.label("Arrastra sobre el lienzo para fijar la guía.");
            for (nombre, util) in [
                ("Perspectiva", Util::Perspectiva),
                ("Circular", Util::Circular),
                ("Paralelas", Util::Paralela),
            ] {
                ui.selectable_value(&mut self.edicion.util, util, nombre);
            }
            if ui.button("Quitar regla").clicked() {
                self.edicion.regla = None;
                self.edicion.guia.clear();
                self.edicion.util = Util::Pincel;
            }
        });
    }
}

#[cfg(test)]
mod pruebas {
    use super::{Pintura, Util};
    use crate::painting::Origen;
    use egui::{Event, TouchPhase};
    use trazo_core::Error;

    fn arrastrar(p: &mut Pintura, util: Util, a: (u32, u32), b: (u32, u32)) -> Result<(), Error> {
        p.edicion.util = util;
        p.editar(Origen::Raton, TouchPhase::Start, Some(a))?;
        p.editar(Origen::Raton, TouchPhase::End, Some(b))
    }

    #[test]
    fn mover_seleccion_con_alfa_y_deshacer_en_un_paso() -> Result<(), Error> {
        let mut p = Pintura::crear(&egui::Context::default())?;
        p.editor.trazar(
            p.actual,
            [(0, 0, [255, 0, 0, 128]), (1, 0, [0, 0, 255, 255])],
        )?;
        arrastrar(&mut p, Util::Rectangulo, (0, 0), (0, 0))?;
        arrastrar(&mut p, Util::Mover, (0, 0), (1, 0))?;
        assert_eq!(p.raster_activo()?[..2], [[0; 4], [128, 0, 127, 255]]);
        p.historial(false);
        assert_eq!(
            p.raster_activo()?[..2],
            [[255, 0, 0, 128], [0, 0, 255, 255]]
        );
        p.historial(true);
        assert_eq!(p.raster_activo()?[..2], [[0; 4], [128, 0, 127, 255]]);
        arrastrar(&mut p, Util::Mover, (1, 0), (3, 0))?;
        assert_eq!(p.raster_activo()?[3], [128, 0, 127, 255]);
        Ok(())
    }

    #[test]
    fn cortar_pegar_y_rehacer_sin_afectar_el_fondo() -> Result<(), Error> {
        let mut p = Pintura::crear(&egui::Context::default())?;
        arrastrar(&mut p, Util::Rectangulo, (0, 0), (2, 0))?;
        arrastrar(&mut p, Util::Relleno, (0, 0), (0, 0))?;
        let tinta = p.raster_activo()?[0];
        assert_ne!(tinta, [0; 4]);
        assert_eq!(p.raster_activo()?[3], [0; 4]);
        p.color = [0; 3];
        arrastrar(&mut p, Util::Gotero, (1, 0), (1, 0))?;
        assert_eq!(p.color, tinta[..3]);
        p.eventos(egui::Rect::ZERO, &[Event::Cut])?;
        assert_eq!(p.raster_activo()?[0], [0; 4]);
        arrastrar(&mut p, Util::Pegar, (10, 1), (10, 1))?;
        assert_eq!(p.raster_activo()?[521..524], [tinta; 3]);
        p.historial(false);
        assert_eq!(p.raster_activo()?[522], [0; 4]);
        p.historial(false);
        assert_eq!(p.raster_activo()?[0..3], [tinta; 3]);
        p.historial(true);
        p.historial(true);
        assert_eq!(p.raster_activo()?[522], tinta);
        Ok(())
    }

    #[test]
    fn girar_en_un_paso_y_cancelar_lazo() -> Result<(), Error> {
        let mut p = Pintura::crear(&egui::Context::default())?;
        arrastrar(&mut p, Util::Rectangulo, (1, 1), (3, 1))?;
        arrastrar(&mut p, Util::Relleno, (1, 1), (1, 1))?;
        let tinta = p.raster_activo()?[513];
        p.edicion.angulo = 90;
        p.transformar()?;
        assert_eq!(p.raster_activo()?[2], tinta);
        assert_eq!(p.raster_activo()?[513], [0; 4]);
        p.historial(false);
        assert_eq!(p.raster_activo()?[513..516], [tinta; 3]);
        assert_eq!(p.raster_activo()?[2], [0; 4]);
        p.edicion.util = Util::Lazo;
        p.editar(Origen::Raton, TouchPhase::Start, Some((1, 1)))?;
        p.cancelar();
        assert!(!p.en_trazo());
        assert!(p.edicion.mascara.is_none());
        Ok(())
    }
}
