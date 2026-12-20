//! @file icons.rs
//! @brief Registro de las fuentes incrustadas para texto e iconos.

use egui::{FontData, FontDefinitions, FontFamily};

const FUENTE_TEXTO: &str = "Cantarell";
const CANTARELL: &[u8] = include_bytes!("../assets/fonts/cantarell-regular.ttf");

macro_rules! incluir_iconos {
    ($($nombre:ident),+ $(,)?) => {
        egui_phosphor::subset! {
            /// @brief Iconos Phosphor incrustados en el binario de TRAZO.
            pub(crate) mod iconos {
                use regular::{$($nombre),+};
            }
        }
        #[cfg(test)]
        const GLIFOS: &[&str] = &[$(iconos::regular::$nombre),+];
    };
}

incluir_iconos! {
    ARROWS_OUT_CARDINAL, ARROW_ELBOW_DOWN_RIGHT, ARROW_LEFT, ARROW_RIGHT, BEZIER_CURVE, COPY, DROP, ERASER, EYE, EYEDROPPER,
    EYE_SLASH, FOLDER_SIMPLE, GRID_FOUR, LASSO, PAINT_BRUSH, PAINT_BUCKET, PAUSE, PLAY, PLUS, REWIND,
    SELECTION,
}

/// @brief Registra texto latino y Phosphor sin depender de las fuentes del sistema.
/// @param contexto Contexto `egui` donde se cargan las definiciones de fuente.
pub(crate) fn registrar(contexto: &egui::Context) {
    let mut fuentes = FontDefinitions::empty();
    fuentes
        .font_data
        .insert(FUENTE_TEXTO.into(), FontData::from_static(CANTARELL).into());
    for familia in [FontFamily::Proportional, FontFamily::Monospace] {
        fuentes
            .families
            .entry(familia)
            .or_default()
            .push(FUENTE_TEXTO.into());
    }
    iconos::regular::add_to_fonts(&mut fuentes);
    contexto.set_fonts(fuentes);
}

#[cfg(test)]
mod pruebas {
    use super::{GLIFOS, iconos, registrar};

    #[test]
    fn subconjunto_incrusta_solo_iconos_usados() {
        const {
            assert!(iconos::regular::FONT_LEN > 0);
            assert!(iconos::regular::FONT_LEN + super::CANTARELL.len() < 48 * 1024);
        }
        assert_eq!(iconos::regular::FONT.len(), iconos::regular::FONT_LEN);
        let contexto = egui::Context::default();
        registrar(&contexto);
        let mut salida = contexto.run_ui(egui::RawInput::default(), |ui| {
            ui.ctx().fonts_mut(|fuentes| {
                let fuente = egui::FontId::proportional(16.);
                let fuentes_interfaz = [
                    include_str!("bootstrap.rs"),
                    include_str!("main.rs"),
                    include_str!("media.rs"),
                    include_str!("painting/editing.rs"),
                    include_str!("painting/motion.rs"),
                    include_str!("painting/timeline.rs"),
                    include_str!("painting/tween.rs"),
                    include_str!("painting/warp.rs"),
                    include_str!("painting.rs"),
                    include_str!("projects.rs"),
                    include_str!("window.rs"),
                    include_str!("../../trazo-core/src/domain/layers.rs"),
                    include_str!("../../trazo-core/src/domain.rs"),
                    include_str!("../../trazo-io/src/media.rs"),
                ];
                for texto in fuentes_interfaz {
                    for linea in texto.lines().filter(|l| !l.trim_start().starts_with("//")) {
                        for caracter in linea
                            .chars()
                            .filter(|c| !c.is_ascii() && !c.is_whitespace())
                        {
                            assert!(
                                fuentes.has_glyphs(&fuente, caracter.encode_utf8(&mut [0; 4])),
                                "{caracter:?} en {linea}"
                            );
                        }
                    }
                }
                for &icono in GLIFOS {
                    assert!(fuentes.has_glyphs(&fuente, icono), "{icono:?}");
                }
            });
        });
        salida.textures_delta.clear();
    }
}
