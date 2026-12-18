#![forbid(unsafe_code)]
//! @file history.rs
//! @brief Referencia de rendimiento de latencia y memoria del historial.

use std::time::Instant;

use trazo_core::{BYTES_BLOQUE, Compresor, Dimensiones, Documento, Editor, Error, SinCompresion};
use trazo_io::Lz4;

const PASOS: usize = 1000;
const LIMITE: usize = 512 * 1024;

fn medir(
    nombre: &str,
    n: usize,
    mut operar: impl FnMut(usize) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut tiempos = Vec::with_capacity(n);
    for i in 0..n {
        let inicio = Instant::now();
        operar(i)?;
        tiempos.push(inicio.elapsed().as_nanos());
    }
    tiempos.sort_unstable();
    println!(
        "{nombre} n={n} p50/p95/p99 (ns) {:?}",
        [50, 95, 99].map(|p| tiempos[(p * n).div_ceil(100) - 1])
    );
    Ok(())
}

fn ejecutar(compresor: impl Compresor, limite: usize) -> Result<(), Error> {
    let mut editor = Editor::crear(
        Documento::crear(Dimensiones::crear(1920, 1080)?),
        compresor,
        limite,
    );
    let id = editor.documento().primero();
    medir("Trazo", PASOS, |i| {
        let x = u32::try_from(i).map_err(|_| Error::FueraDelLienzo)?;
        assert!(editor.trazar(id, [(x % 128, x / 128, [7, 8, 9, 255])])?);
        Ok(())
    })?;
    println!("Historial {} bytes de {limite}", editor.memoria_bytes());
    assert!(editor.memoria_bytes() <= limite);
    medir("Deshacer", PASOS, |_| {
        assert!(editor.deshacer()?);
        Ok(())
    })?;
    assert_eq!(editor.documento().obtener_capa(id)?.contar_bloques(), 0);
    medir("Rehacer", PASOS, |_| {
        assert!(editor.rehacer()?);
        Ok(())
    })?;
    medir("Duplicar", PASOS, |_| {
        editor.duplicar_fotograma(id)?;
        Ok(())
    })?;
    let copia = editor.duplicar_fotograma(id)?;
    editor.trazar(copia, [(0, 0, [0; 4])])?;
    assert_eq!(
        editor.documento().obtener_capa(id)?.leer_pixel(0, 0)?,
        [7, 8, 9, 255]
    );
    if let Ok(estado) = std::fs::read_to_string("/proc/self/status") {
        for linea in estado
            .lines()
            .filter(|l| l.starts_with("VmRSS:") || l.starts_with("VmHWM:"))
        {
            println!("{linea}");
        }
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let variante = std::env::var("TRAZO_BENCH");
    if variante.is_err() {
        for modo in ["lz4", "raw"] {
            let estado = std::process::Command::new(std::env::current_exe()?)
                .env("TRAZO_BENCH", modo)
                .status()?;
            if !estado.success() {
                return Err("Falló la medición".into());
            }
        }
        return Ok(());
    }
    for vuelta in ["Calentamiento", "Medición"] {
        if variante.as_deref() == Ok("lz4") {
            println!("{vuelta} LZ4");
            ejecutar(Lz4, LIMITE)?;
        } else {
            println!("{vuelta} sin compresión");
            ejecutar(SinCompresion, (BYTES_BLOQUE + 256) * PASOS)?;
        }
    }
    Ok(())
}
