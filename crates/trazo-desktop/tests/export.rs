#![forbid(unsafe_code)]
//! @file export.rs
//! @brief Pruebas de exportación PAM con el motor CPU.

use trazo_core::{Capa, Dimensiones, exportar_capa};
use trazo_io::{ErrorSalida, SalidaPam};
use trazo_render::MotorCpu;

#[test]
fn exportar_preserva_alfa_y_orden() -> Result<(), ErrorSalida> {
    let mut capa = Capa::crear(Dimensiones::crear(2, 2)?);
    let mut salida = SalidaPam(Vec::new());
    let cabecera = b"P7\nWIDTH 2\nHEIGHT 2\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n";
    capa.escribir_pixel(1, 0, [1, 2, 3, 4])?;
    capa.escribir_pixel(0, 1, [5, 6, 7, 255])?;
    exportar_capa(&capa, &MotorCpu, &mut salida)?;
    assert!(salida.0.starts_with(cabecera));
    assert_eq!(
        salida.0[cabecera.len()..],
        [0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 255, 0, 0, 0, 0]
    );
    Ok(())
}

#[test]
fn propagar_error_de_escritura() -> Result<(), ErrorSalida> {
    let capa = Capa::crear(Dimensiones::crear(1, 1)?);
    let mut limitado = [0_u8; 4];
    let mut salida = SalidaPam(&mut limitado[..]);
    assert!(matches!(
        exportar_capa(&capa, &MotorCpu, &mut salida),
        Err(ErrorSalida::Escritura(_))
    ));
    Ok(())
}

#[test]
fn importar_y_exportar_desde_consola() -> Result<(), Box<dyn std::error::Error>> {
    use std::process::Command;

    let dir = tempfile::tempdir()?;
    let origen = dir.path().join("imagen.png");
    let proyecto = dir.path().join("imagen.trazo");
    let destino = dir.path().join("imagen.webp");
    let d = trazo_core::Dimensiones::crear(3, 5)?;
    let color = [155, 19, 42, 91];
    trazo_io::exportar(&origen, d, 24, 1, |_| Ok(vec![color; 15]), || false)?;
    let exe = env!("CARGO_BIN_EXE_trazo-desktop");
    assert!(
        Command::new(exe)
            .arg("--importar-imagen")
            .arg(origen)
            .arg(&proyecto)
            .status()?
            .success()
    );
    assert!(
        Command::new(exe)
            .arg("--exportar")
            .arg(proyecto)
            .arg(&destino)
            .args(["3", "5"])
            .status()?
            .success()
    );
    let imagen = trazo_io::importar_imagen(&destino, None)?;
    assert_eq!(imagen.dimensiones(), d);
    assert_eq!(imagen.leer_pixel(2, 4)?, color);
    Ok(())
}
