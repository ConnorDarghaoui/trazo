//! @file window.rs
//! @brief Ventana nativa y bucle de eventos con winit, egui y wgpu.

use std::error::Error;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Color32, ColorImage, TextureHandle, TextureOptions, ViewportId};
use egui_wgpu::{RendererOptions, WgpuConfiguration, WgpuSetup, winit::Painter};
use futures_lite::future::block_on;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowId};

use trazo_core::{Capa, Dimensiones};
use trazo_render::MotorCpu;

use crate::painting::{Pintura, TAMANO};
use crate::projects::Archivos;

const VISTA: ViewportId = ViewportId::ROOT;
const INTERVALO_SONDEO: Duration = Duration::from_millis(33);

/// @brief Estado gráfico y de entrada asociado a la ventana principal.
struct Ventana {
    ventana: Arc<Window>,
    entrada: egui_winit::State,
    pintor: Painter,
    lienzo: Lienzo,
    proximo_sondeo: Option<Instant>,
    proximo_repintado: Option<Instant>,
}

/// @brief Estado de interfaz del editor: pintura, archivos, paneles y confirmación de cierre.
struct Lienzo {
    pintura: Pintura,
    archivos: Archivos,
    paneles: bool,
    zoom: f32,
    desplazamiento: egui::Vec2,
    mostrar_ejemplo: bool,
    cierre: Cierre,
    patron: TextureHandle,
    texturas: Option<[TextureHandle; 2]>,
    superponer: bool,
}

/// @brief Estado de confirmación al cerrar la ventana con cambios pendientes.
enum Cierre {
    Abierto,
    Confirmar,
    Descartar,
}

/// @brief Controlador de ciclo de vida `winit` para la aplicación de escritorio.
#[derive(Default)]
struct Aplicacion {
    vista: Option<Ventana>,
    error: Option<Box<dyn Error>>,
}

/// @brief Crea la textura repetible de `18 × 18` px (1,3 KiB) para el fondo punteado.
/// @param contexto Contexto `egui` donde registrar el patrón.
/// @return Textura repetible con un punto de `2 × 2` px.
fn crear_patron(contexto: &egui::Context) -> TextureHandle {
    const PASO: usize = 18;
    let mut pixeles = vec![Color32::TRANSPARENT; PASO * PASO];
    let punto = Color32::from_rgb(48, 52, 58);
    for y in 0..2 {
        for x in 0..2 {
            pixeles[y * PASO + x] = punto;
        }
    }
    let imagen = ColorImage::new([PASO, PASO], pixeles);
    contexto.load_texture("grid_dot", imagen, TextureOptions::NEAREST_REPEAT)
}

/// @brief Genera las dos texturas de ejemplo compuestas por CPU para comparación visual.
/// @param contexto Contexto `egui` donde registrar las texturas.
/// @return Arreglo `[base, compuesta]` o error de composición.
fn crear_texturas(contexto: &egui::Context) -> Result<[TextureHandle; 2], Box<dyn Error>> {
    let [ancho, alto] = TAMANO;
    let dimensiones = Dimensiones::crear(u32::try_from(ancho)?, u32::try_from(alto)?)?;
    let mut base = Capa::crear(dimensiones);
    let mut frente = Capa::crear(dimensiones);
    for y in 0..dimensiones.alto_px() {
        for x in 0..dimensiones.ancho_px() {
            if x.abs_diff(201).pow(2) + y.abs_diff(160).pow(2) <= 110 * 110 {
                base.escribir_pixel(x, y, [36, 112, 229, 255])?;
            }
            if x.abs_diff(311).pow(2) + y.abs_diff(160).pow(2) <= 110 * 110 {
                frente.escribir_pixel(x, y, [238, 86, 64, 184])?;
            }
        }
    }
    let mut pixeles = vec![[0; 4]; ancho * alto];
    let mut cargar = |nombre: &str, capas: &[&Capa]| -> Result<TextureHandle, trazo_core::Error> {
        MotorCpu.componer(capas, &mut pixeles)?;
        let imagen = ColorImage::from_rgba_unmultiplied(TAMANO, pixeles.as_flattened());
        Ok(contexto.load_texture(nombre, imagen, TextureOptions::NEAREST))
    };
    Ok([
        cargar("base", &[&base])?,
        cargar("composite", &[&base, &frente])?,
    ])
}

impl Lienzo {
    /// @brief Configura el tema oscuro y crea el estado inicial del editor.
    /// @param contexto Contexto `egui`.
    /// @return `Lienzo` listo para dibujar o error de inicialización.
    fn crear(contexto: &egui::Context) -> Result<Self, Box<dyn Error>> {
        let mut tema = egui::Visuals::dark();
        tema.panel_fill = Color32::from_rgb(41, 44, 49);
        tema.widgets.inactive.weak_bg_fill = Color32::from_rgb(52, 56, 63);
        tema.widgets.inactive.bg_stroke = egui::Stroke::new(1., Color32::from_rgb(72, 77, 86));
        tema.selection.bg_fill = Color32::from_rgb(61, 82, 139);
        tema.selection.stroke.color = Color32::from_rgb(139, 170, 255);
        tema.override_text_color = Some(Color32::from_rgb(232, 234, 240));
        contexto.set_visuals(tema);
        Ok(Self {
            pintura: Pintura::crear(contexto)?,
            archivos: Archivos::crear(),
            patron: crear_patron(contexto),
            texturas: None,
            superponer: true,
            paneles: true,
            zoom: 1.,
            desplazamiento: egui::Vec2::ZERO,
            mostrar_ejemplo: false,
            cierre: Cierre::Abierto,
        })
    }

    /// @brief Construye la barra superior, paneles laterales y área central del lienzo.
    /// @param ui Contexto de dibujo `egui`.
    fn dibujar(&mut self, ui: &mut egui::Ui) {
        let activo = matches!(self.cierre, Cierre::Abierto);
        if activo && self.pintura.mostrar_previa_poses(ui) {
            return;
        }
        let amplio = ui.available_width() >= 1100.;
        let barra = egui::Frame::side_top_panel(ui.style()).fill(Color32::from_rgb(37, 40, 44));
        egui::Panel::top("toolbar").frame(barra).show(ui, |ui| {
            if activo {
                self.archivos.mostrar(ui, &mut self.pintura);
            }
            ui.horizontal_wrapped(|ui| {
                ui.set_min_height(32.);
                ui.strong("TRAZO");
                ui.separator();
                if activo {
                    ui.add_enabled_ui(
                        !self.archivos.bloquea_edicion()
                            && !self.pintura.en_trazo()
                            && !self.pintura.reproduciendo(),
                        |ui| {
                            self.pintura.acciones(ui);
                            ui.toggle_value(&mut self.paneles, "Paneles");
                            if ui
                                .button(format!("Ajustar · {:.0} %", self.zoom * 100.))
                                .on_hover_text(
                                    "Rueda para ampliar. Espacio y arrastre para desplazar",
                                )
                                .clicked()
                            {
                                self.zoom = 1.;
                                self.desplazamiento = egui::Vec2::ZERO;
                            }
                        },
                    );
                    ui.checkbox(&mut self.mostrar_ejemplo, "Ejemplo");
                    if self.mostrar_ejemplo {
                        ui.checkbox(&mut self.superponer, "Capa coral");
                    }
                } else {
                    ui.label("El dibujo no está guardado.");
                    if ui.button("Volver").clicked() {
                        self.cierre = Cierre::Abierto;
                    }
                    if ui.button("Descartar y salir").clicked() {
                        self.cierre = Cierre::Descartar;
                    }
                }
            });
        });
        let disponible = activo && !self.archivos.bloquea_edicion() && !self.pintura.en_trazo();
        egui::Panel::bottom("timeline")
            .resizable(true)
            .default_size(196.)
            .size_range(155.0..=ui.available_height().max(310.) * 0.5)
            .show(ui, |ui| {
                ui.add_enabled_ui(disponible, |ui| self.pintura.linea(ui));
            });
        egui::Panel::left("tools")
            .frame(barra)
            .exact_size(50.)
            .show(ui, |ui| {
                ui.add_enabled_ui(disponible && self.pintura.editable(), |ui| {
                    self.pintura.herramientas(ui)
                });
            });
        if self.paneles {
            if amplio {
                egui::Panel::right("brush")
                    .default_size(300.)
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            ui.add_enabled_ui(disponible && self.pintura.editable(), |ui| {
                                self.pintura.ajustes(ui, true)
                            });
                        });
                    });
            }
            egui::Panel::right("layers")
                .default_size(270.)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.add_enabled_ui(disponible && self.pintura.editable(), |ui| {
                            if !amplio {
                                self.pintura.ajustes(ui, false);
                                ui.separator();
                            }
                            self.pintura.panel_capas(ui);
                            self.pintura.panel_movimiento(ui);
                        });
                    });
                });
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(28, 30, 33))
                    .inner_margin(18),
            )
            .show(ui, |ui| {
                let fondo = ui.max_rect();
                let uv_patron = egui::Rect::from_min_max(
                    egui::Pos2::ZERO,
                    egui::pos2(fondo.width() / 18., fondo.height() / 18.),
                );
                ui.painter()
                    .image(self.patron.id(), fondo, uv_patron, Color32::WHITE);
                let tamano_lienzo = egui::vec2(TAMANO[0] as f32, TAMANO[1] as f32);
                let escala = (ui.available_size() / tamano_lienzo).min_elem().max(0.);
                let centro = fondo.center();
                let mano = disponible
                    && !ui.ctx().text_edit_focused()
                    && ui.input(|i| i.key_down(egui::Key::Space));
                ui.set_clip_rect(ui.clip_rect().intersect(fondo));
                if disponible
                    && !egui::Popup::is_any_open(ui.ctx())
                    && let Some(pos) = ui
                        .input(|i| i.pointer.hover_pos())
                        .filter(|p| fondo.contains(*p))
                {
                    if mano {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                        if ui.input(|i| i.pointer.primary_down()) {
                            self.desplazamiento += ui.input(|i| i.pointer.delta());
                        }
                    }
                    let rueda = ui.input(|i| i.smooth_scroll_delta.y);
                    if rueda != 0. {
                        let zoom = (self.zoom * (rueda * 0.004).exp()).clamp(0.25, 16.);
                        let ancla = pos - centro;
                        self.desplazamiento =
                            ancla - (ancla - self.desplazamiento) * (zoom / self.zoom);
                        self.zoom = zoom;
                    }
                }
                let tamano = tamano_lienzo * escala * self.zoom;
                let limite = (fondo.size() + tamano) * 0.5 - egui::vec2(16., 16.);
                let limite = limite.max(egui::Vec2::ZERO);
                self.desplazamiento = self.desplazamiento.clamp(-limite, limite);
                let area = egui::Rect::from_center_size(centro + self.desplazamiento, tamano);
                let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
                ui.painter().rect_filled(area, 0., egui::Color32::WHITE);
                if self.mostrar_ejemplo {
                    if self.texturas.is_none()
                        && let Ok(texturas) = crear_texturas(ui.ctx())
                    {
                        self.texturas = Some(texturas);
                    }
                    if let Some(texturas) = &self.texturas {
                        let textura = &texturas[usize::from(self.superponer)];
                        ui.painter()
                            .image(textura.id(), area, uv, egui::Color32::WHITE);
                    }
                } else {
                    self.texturas = None;
                }
                self.pintura.mostrar(
                    ui,
                    area,
                    uv,
                    activo && !mano && !self.archivos.bloquea_edicion() && self.pintura.editable(),
                );
            });
        if activo {
            self.pintura.mostrar_previa_poses(ui);
        }
    }
}

/// @brief Configura `wgpu` priorizando adaptadores de hardware y backend Vulkan sobre DX12.
/// @param wgpu_setup Origen de instancia y superficie.
/// @return Configuración lista para `egui_wgpu`.
fn configurar_graficos(wgpu_setup: WgpuSetup) -> WgpuConfiguration {
    let mut configuracion = WgpuConfiguration {
        wgpu_setup,
        ..Default::default()
    };
    if let WgpuSetup::CreateNew(opciones) = &mut configuracion.wgpu_setup {
        opciones.instance_descriptor.backends = wgpu::Backends::VULKAN | wgpu::Backends::DX12;
        opciones.native_adapter_selector = Some(Arc::new(|adaptadores, superficie| {
            adaptadores
                .iter()
                .filter(|a| superficie.is_none_or(|s| a.is_surface_supported(s)))
                .min_by_key(|a| {
                    let info = a.get_info();
                    (
                        info.device_type == wgpu::DeviceType::Cpu,
                        info.backend != wgpu::Backend::Vulkan,
                    )
                })
                .cloned()
                .ok_or_else(|| "No hay adaptador compatible con la ventana".into())
        }));
    }
    configuracion
}

impl Ventana {
    /// @brief Crea la ventana nativa, inicializa `wgpu` y enlaza `egui_winit`.
    /// @param eventos Bucle de eventos activo de `winit`.
    /// @return `Ventana` configurada o error de ventana/gráficos.
    fn crear(eventos: &ActiveEventLoop) -> Result<Self, Box<dyn Error>> {
        let atributos = Window::default_attributes()
            .with_title("TRAZO 7.0")
            .with_inner_size(LogicalSize::new(1360, 800));
        let ventana = Arc::new(eventos.create_window(atributos)?);
        let contexto = egui::Context::default();
        let configuracion = configurar_graficos(WgpuSetup::from_display_handle(ventana.clone()));
        let mut pintor = block_on(Painter::new(
            contexto.clone(),
            configuracion,
            false,
            RendererOptions::default(),
        ));
        block_on(pintor.set_window(VISTA, Some(ventana.clone())))?;
        if let Some(estado) = pintor.render_state() {
            let info = estado.adapter.get_info();
            println!("TRAZO · {:?} · {}", info.backend, info.name);
        }
        let lienzo = Lienzo::crear(&contexto)?;
        let entrada = egui_winit::State::new(
            contexto,
            VISTA,
            eventos,
            None,
            ventana.theme(),
            pintor.max_texture_side(),
        );
        ventana.request_redraw();
        Ok(Self {
            ventana,
            entrada,
            pintor,
            lienzo,
            proximo_sondeo: None,
            proximo_repintado: None,
        })
    }

    /// @brief Ejecuta un pase de `egui`, tesela formas y presenta en la superficie `wgpu`.
    fn presentar(&mut self) {
        let tamano = self.ventana.inner_size();
        if tamano.width == 0 || tamano.height == 0 {
            self.proximo_repintado = None;
            return;
        }
        let contexto = self.entrada.egui_ctx().clone();
        let datos = self.entrada.take_egui_input(&self.ventana);
        let mut salida = contexto.run_ui(datos, |ui| {
            self.lienzo.dibujar(ui);
        });
        self.proximo_repintado = salida.viewport_output.get(&VISTA).and_then(|vista| {
            (vista.repaint_delay != Duration::MAX)
                .then(|| Instant::now().checked_add(vista.repaint_delay))
                .flatten()
        });
        self.entrada
            .handle_platform_output(&self.ventana, salida.platform_output);
        let formas = contexto.tessellate(salida.shapes, salida.pixels_per_point);
        self.pintor.paint_and_update_textures(
            VISTA,
            salida.pixels_per_point,
            [0.1, 0.1, 0.1, 1.],
            &formas,
            &mut salida.textures_delta,
            Vec::new(),
            &self.ventana,
        );
    }
}

impl ApplicationHandler for Aplicacion {
    fn about_to_wait(&mut self, eventos: &ActiveEventLoop) {
        if let Some(v) = self.vista.as_mut() {
            let archivos = &mut v.lienzo.archivos;
            let ahora = Instant::now();
            if ahora >= archivos.proximo {
                archivos.revisar_autoguardado(&v.lienzo.pintura, ahora);
                v.ventana.request_redraw();
            }
            if archivos.ocupado() {
                let sondeo = v.proximo_sondeo.get_or_insert(ahora + INTERVALO_SONDEO);
                if ahora >= *sondeo {
                    *sondeo = ahora + INTERVALO_SONDEO;
                    v.ventana.request_redraw();
                }
            } else {
                v.proximo_sondeo = None;
            }
            let mut siguiente = archivos.proximo;
            if let Some(sondeo) = v.proximo_sondeo {
                siguiente = siguiente.min(sondeo);
            }
            let tamano = v.ventana.inner_size();
            if tamano.width > 0 && tamano.height > 0 {
                for plazo in [v.proximo_repintado, v.lienzo.pintura.proximo_fotograma()]
                    .into_iter()
                    .flatten()
                {
                    if ahora >= plazo {
                        v.ventana.request_redraw();
                    } else {
                        siguiente = siguiente.min(plazo);
                    }
                }
            }
            eventos.set_control_flow(winit::event_loop::ControlFlow::WaitUntil(siguiente));
        }
    }

    fn resumed(&mut self, eventos: &ActiveEventLoop) {
        if self.vista.is_none() {
            match Ventana::crear(eventos) {
                Ok(vista) => self.vista = Some(vista),
                Err(error) => {
                    self.error = Some(error);
                    eventos.exit();
                }
            }
        }
    }
    fn window_event(&mut self, eventos: &ActiveEventLoop, id: WindowId, evento: WindowEvent) {
        let Some(vista) = self.vista.as_mut() else {
            return;
        };
        if id != vista.ventana.id() {
            return;
        }
        let respuesta = vista.entrada.on_window_event(&vista.ventana, &evento);
        match evento {
            WindowEvent::CloseRequested if vista.lienzo.archivos.ocupado() => {
                vista.ventana.request_redraw()
            }
            WindowEvent::CloseRequested if vista.lienzo.pintura.tiene_cambios() => {
                vista.lienzo.pintura.cancelar();
                vista.lienzo.cierre = Cierre::Confirmar;
                vista.ventana.request_redraw();
            }
            WindowEvent::CloseRequested => eventos.exit(),
            WindowEvent::RedrawRequested => {
                vista.presentar();
                if matches!(vista.lienzo.cierre, Cierre::Descartar) {
                    eventos.exit();
                }
            }
            WindowEvent::Resized(tamano) => {
                if let (Some(ancho), Some(alto)) = (
                    NonZeroU32::new(tamano.width),
                    NonZeroU32::new(tamano.height),
                ) {
                    vista.pintor.on_window_resized(VISTA, ancho, alto);
                    vista.ventana.request_redraw();
                }
            }
            _ if respuesta.repaint => vista.ventana.request_redraw(),
            _ => {}
        }
    }
}

/// @brief Inicia el bucle de eventos nativo y abre la ventana principal de TRAZO.
/// @return `Ok(())` al cerrar o el error de arranque/ejecución.
pub(crate) fn abrir() -> Result<(), Box<dyn Error>> {
    let eventos = EventLoop::new()?;
    let mut aplicacion = Aplicacion::default();
    eventos.run_app(&mut aplicacion)?;
    aplicacion.error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod pruebas {
    use egui_wgpu::{RenderState, RendererOptions, ScreenDescriptor, WgpuSetup};
    use futures_lite::future::block_on;

    use super::{Lienzo, configurar_graficos};

    #[test]
    fn pintar_al_alternar_paneles_en_vista_amplia() -> Result<(), Box<dyn std::error::Error>> {
        let contexto = egui::Context::default();
        let mut lienzo = Lienzo::crear(&contexto)?;
        for paneles in [true, false, true] {
            lienzo.paneles = paneles;
            for pressed in [true, false] {
                let datos = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1360., 800.),
                    )),
                    events: vec![egui::Event::PointerButton {
                        pos: egui::pos2(400., 400.),
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                };
                let mut salida = contexto.run_ui(datos, |ui| lienzo.dibujar(ui));
                salida.textures_delta.clear(); // Prueba de entrada sin dispositivo gráfico.
                assert!(!salida.shapes.is_empty());
                assert_eq!(lienzo.pintura.en_trazo(), pressed);
            }
        }
        Ok(())
    }

    #[test]
    fn desplazar_sin_pintar_con_espacio() -> Result<(), Box<dyn std::error::Error>> {
        use egui::{Event, Key, Modifiers, PointerButton, pos2};
        let contexto = egui::Context::default();
        let mut lienzo = Lienzo::crear(&contexto)?;
        lienzo.zoom = 2.;
        let inicio = pos2(390., 320.);
        let tecla = Event::Key {
            key: Key::Space,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let pulsar = Event::PointerButton {
            pos: inicio,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        };
        for events in [
            vec![Event::PointerMoved(inicio)],
            vec![tecla, pulsar],
            vec![Event::PointerMoved(pos2(410., 330.))],
        ] {
            let datos = egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1360., 800.),
                )),
                ..Default::default()
            };
            let mut salida = contexto.run_ui(datos, |ui| lienzo.dibujar(ui));
            salida.textures_delta.clear();
        }
        assert_eq!(lienzo.desplazamiento, egui::vec2(20., 10.));
        assert!(!lienzo.pintura.tiene_cambios());
        Ok(())
    }

    #[test]
    #[ignore = "Requiere adaptador wgpu"]
    fn presentar_sin_ventana() -> Result<(), Box<dyn std::error::Error>> {
        let configuracion = configurar_graficos(WgpuSetup::without_display_handle());
        let instancia = block_on(configuracion.wgpu_setup.new_instance());
        let estado = block_on(RenderState::create(
            &configuracion,
            &instancia,
            None,
            RendererOptions::default(),
        ))?;
        println!("{:?}", estado.adapter.get_info());
        let dispositivo = &estado.device;
        let textura = dispositivo.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 900,
                height: 620,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: estado.target_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let vista = textura.create_view(&Default::default());
        let contexto = egui::Context::default();
        let mut lienzo = Lienzo::crear(&contexto)?;
        let mut motor = estado.renderer.write();
        lienzo.mostrar_ejemplo = true;
        for (visible, con_pose) in [(true, false), (false, false), (false, true)] {
            if con_pose {
                use trazo_core::{Capas, Deformacion, EntradaCapa, TipoDeformacion};
                let original = lienzo.pintura.capas()?.activa();
                let pose = Deformacion::crear(
                    original.pixeles.dimensiones(),
                    TipoDeformacion::Malla {
                        columnas: 3,
                        filas: 3,
                        bicubica: true,
                    },
                )?
                .mover(&[5], [10, 5])?;
                let capas = Capas::reconstruir(
                    vec![EntradaCapa {
                        deformacion: Some(pose),
                        ..original.clone()
                    }],
                    original.id,
                )?;
                lienzo.pintura.cargar(capas.into(), true)?;
            }
            lienzo.superponer = visible;
            let datos = egui::RawInput {
                events: vec![egui::Event::PointerButton {
                    pos: egui::pos2(450., 310.),
                    button: egui::PointerButton::Primary,
                    pressed: visible,
                    modifiers: egui::Modifiers::NONE,
                }],
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900., 620.),
                )),
                ..Default::default()
            };
            let mut salida = contexto.run_ui(datos, |ui| lienzo.dibujar(ui));
            assert!(lienzo.pintura.tiene_cambios());
            let formas = contexto.tessellate(salida.shapes, salida.pixels_per_point);
            if con_pose {
                assert!(formas.iter().any(|f|matches!(&f.primitive,egui::epaint::Primitive::Mesh(m) if m.vertices.len()==19*19 && m.indices.len()==18*18*6)));
            }
            let id = lienzo
                .texturas
                .as_ref()
                .ok_or("Faltan las texturas de ejemplo")?[usize::from(visible)]
            .id();
            assert!(formas.iter().any(
                |f| matches!(&f.primitive,egui::epaint::Primitive::Mesh(m) if m.texture_id==id)
            ));
            for (id, cambios) in salida.textures_delta.set.drain() {
                for imagen in cambios {
                    motor.update_texture(dispositivo, &estado.queue, id, &imagen);
                }
            }
            let pantalla = ScreenDescriptor {
                size_in_pixels: [900, 620],
                pixels_per_point: salida.pixels_per_point,
            };
            let mut comandos = dispositivo.create_command_encoder(&Default::default());
            let previos = motor.update_buffers(
                dispositivo,
                &estado.queue,
                &mut comandos,
                &formas,
                &pantalla,
            );
            let pase = comandos.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &vista,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                ..Default::default()
            });
            motor.render(&mut pase.forget_lifetime(), &formas, &pantalla);
            estado
                .queue
                .submit(previos.into_iter().chain([comandos.finish()]));
            dispositivo.poll(wgpu::PollType::wait_indefinitely())?;
            for id in salida.textures_delta.free.drain() {
                motor.free_texture(&id);
            }
        }
        Ok(())
    }
}
