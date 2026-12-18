//! @file bootstrap.rs
//! @brief Ensamblaje de adaptadores y arranque de casos de uso.

use std::ffi::OsString;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use trazo_core::{Capas, Dimensiones, Documento, Editor, exportar_capa};
use trazo_io::{Lz4, SalidaPam, abrir_animacion, guardar_animacion, importar_imagen};
use trazo_render::MotorCpu;

const AZUL: [u8; 4] = [36, 112, 229, 255];
const CORAL: [u8; 4] = [238, 86, 64, 255];

/// @brief Inicia la ventana (`--ventana`) o ejecuta la demostración de consola y exportación PAM.
/// @param argumentos Argumentos de línea de comandos sin el nombre del ejecutable.
/// @return `Ok(())` al completar o el primer error recuperable de ejecución o E/S.
pub fn ejecutar(argumentos: &[OsString]) -> Result<(), Box<dyn std::error::Error>> {
    if argumentos == ["--ventana"] || cfg!(windows) && argumentos.is_empty() {
        return crate::window::abrir();
    }
    if argumentos == ["--licencias"] {
        print!("{}", include_str!("../assets/fonts/cantarell-ofl.txt"));
        #[cfg(all(windows, feature = "embedded-encoder"))]
        print!("{}", include_str!("../../../encoder/license.txt"));
        return Ok(());
    }
    match argumentos {
        [modo, entrada, destino] if modo == "--importar-imagen" => {
            let capa = importar_imagen(Path::new(entrada), None)?;
            guardar_animacion(
                Path::new(destino),
                &Capas::inicial(capa).into(),
                None,
                || false,
            )?;
            return Ok(());
        }
        [modo, entrada, destino, ancho, alto, posicion @ ..]
            if modo == "--exportar" && posicion.len() <= 1 =>
        {
            let d = Dimensiones::crear(
                ancho.to_str().ok_or("Ancho inválido")?.parse()?,
                alto.to_str().ok_or("Alto inválido")?.parse()?,
            )?;
            let animacion = abrir_animacion(Path::new(entrada), d)?;
            let actual = posicion
                .first()
                .map_or(Ok(0), |p| p.to_string_lossy().parse())?;
            return Ok(crate::media::exportar_animacion(
                Path::new(destino),
                &animacion,
                actual,
                || false,
            )?);
        }
        _ => {}
    }
    let dimensiones = Dimensiones::crear(256, 128)?;
    let documento = Documento::crear(dimensiones);
    let original = documento.primero();
    if argumentos.len() > 1 {
        return Err("Uso: trazo-desktop [--ventana | salida.pam | --importar-imagen entrada salida.trazo | --exportar entrada.trazo salida ancho alto [tiempo]]".into());
    }
    let mut editor = Editor::crear(documento, Lz4, 8 * 1024 * 1024);
    editor.trazar(
        original,
        (32..96).flat_map(|y| (32..224).map(move |x| (x, y, AZUL))),
    )?;
    let copia = editor.duplicar_fotograma(original)?;
    editor.trazar(
        copia,
        (32..96).flat_map(|y| (128..224).map(move |x| (x, y, CORAL))),
    )?;
    if !editor.deshacer()?
        || editor
            .documento()
            .obtener_capa(copia)?
            .leer_pixel(128, 32)?
            != AZUL
        || !editor.rehacer()?
    {
        return Err("Falló el historial".into());
    }
    println!(
        "Historial con LZ4 · {} bytes · Deshacer y rehacer verificados.",
        editor.memoria_bytes()
    );
    let documento = editor.documento();
    if documento.obtener_capa(original)?.leer_pixel(128, 32)? != AZUL
        || documento.obtener_capa(copia)?.leer_pixel(128, 32)? != CORAL
    {
        return Err("Falló el aislamiento de la copia".into());
    }
    println!(
        "TRAZO 7.0 · {} fotogramas · Original intacto tras editar la copia.",
        documento.contar_fotogramas()
    );
    if let Some(ruta) = argumentos.first() {
        let archivo = File::create_new(ruta)?;
        let mut salida = SalidaPam(BufWriter::new(archivo));
        exportar_capa(documento.obtener_capa(copia)?, &MotorCpu, &mut salida)?;
        println!("Copia exportada en formato PAM RGBA.");
    }
    Ok(())
}
