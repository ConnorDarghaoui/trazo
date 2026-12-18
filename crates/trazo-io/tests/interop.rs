#![forbid(unsafe_code)]
//! @file interop.rs
//! @brief Pruebas de interoperabilidad LZ4 con la herramienta externa.

use std::io::Write;
use std::process::{Command, Stdio};

use trazo_core::{BYTES_BLOQUE, Compresor};
use trazo_io::Lz4;

fn ejecutar(argumentos: &[&str], datos: &[u8]) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let mut proceso = Command::new("lz4")
        .args(argumentos)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    proceso
        .stdin
        .take()
        .ok_or("Falta la entrada")?
        .write_all(datos)?;
    let salida = proceso.wait_with_output()?;
    assert!(salida.status.success());
    Ok(salida.stdout)
}

#[test]
#[ignore = "Requiere el ejecutable lz4"]
fn intercambiar_bloque_con_referencia() -> Result<(), Box<dyn std::error::Error>> {
    let mut datos = vec![0u8; BYTES_BLOQUE];
    for (i, b) in datos.iter_mut().enumerate() {
        if i % 513 < 283 {
            *b = i.to_le_bytes()[0];
        }
    }
    let comprimido = Lz4.comprimir(&datos)?.ok_or("Sin ahorro")?;
    // Marco independiente de 64 KiB sin suma de contenido.
    let mut marco = vec![4, 34, 77, 24, 96, 64, 130];
    marco.extend_from_slice(&u32::try_from(comprimido.len())?.to_le_bytes());
    marco.extend(comprimido);
    marco.extend([0; 4]);
    assert_eq!(ejecutar(&["-dc"], &marco)?, datos);
    let externo = ejecutar(&["-z", "-c", "-B4", "-BI", "--no-frame-crc"], &datos)?;
    let mut recuperado = vec![0; BYTES_BLOQUE];
    Lz4.descomprimir(&externo[11..externo.len() - 4], &mut recuperado)?;
    assert_eq!(recuperado, datos);
    Ok(())
}
