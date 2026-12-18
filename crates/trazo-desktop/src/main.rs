#![forbid(unsafe_code)]
#![cfg_attr(windows, windows_subsystem = "windows")]
//! @file main.rs
//! @brief Punto de entrada de la aplicación de escritorio.

mod bootstrap;
mod icons;
mod media;
mod painting;
mod projects;
mod window;

use std::process::ExitCode;

/// @brief Delega la ejecución en `bootstrap::ejecutar` y traduce el resultado a código de salida.
/// @return `ExitCode::SUCCESS` o `ExitCode::FAILURE` tras imprimir el error.
fn main() -> ExitCode {
    let argumentos = std::env::args_os().skip(1).collect::<Vec<_>>();
    match bootstrap::ejecutar(&argumentos) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("TRAZO · {error}");
            ExitCode::FAILURE
        }
    }
}
