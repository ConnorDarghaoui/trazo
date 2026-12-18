#![forbid(unsafe_code)]
//! @file editing.rs
//! @brief Referencia de rendimiento de selección, copia y consulta de máscaras.

use std::hint::black_box;
use std::time::Instant;

use trazo_core::{Dimensiones, Error, Mascara};

fn memoria() {
    if let Ok(estado) = std::fs::read_to_string("/proc/self/status") {
        for linea in estado
            .lines()
            .filter(|s| s.starts_with("VmRSS:") || s.starts_with("VmHWM:"))
        {
            println!("{linea}");
        }
    }
}

fn main() -> Result<(), Error> {
    let d = Dimensiones::crear(512, 320)?;
    let pixeles = vec![[24, 35, 54, 255]; 512 * 320];
    let seleccion = Mascara::seleccionar(d, &[(0, 0), (127, 127)])?;
    let copia = seleccion.copiar(&pixeles)?;
    println!(
        "Máscara {} B, recorte 128 × 128 {} B, vista {} B",
        seleccion.memoria_bytes(),
        copia.memoria_bytes(),
        std::mem::size_of_val(&pixeles[..])
    );
    let rellenar = || Mascara::region(d, black_box(&pixeles), (0, 0), None);
    assert_eq!(rellenar()?.puntos().count(), pixeles.len());
    let mut tiempos = [0; 100];
    for tiempo in &mut tiempos {
        let inicio = Instant::now();
        black_box(rellenar()?);
        *tiempo = inicio.elapsed().as_micros();
    }
    tiempos.sort_unstable();
    println!(
        "Región 512 × 320 p50/p95/p99 (µs) {}/{}/{}",
        tiempos[49], tiempos[94], tiempos[98]
    );
    memoria();
    black_box((copia, seleccion, pixeles));
    Ok(())
}
