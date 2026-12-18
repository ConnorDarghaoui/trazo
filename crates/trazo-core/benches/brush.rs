#![forbid(unsafe_code)]
//! @file brush.rs
//! @brief Referencia de rendimiento de sellos de pincel RGBA8.

use std::hint::black_box;
use std::time::Instant;

use trazo_core::{Dimensiones, Error, Muestra, Trazo};

fn main() -> Result<(), Error> {
    let dimensiones = Dimensiones::crear(1920, 1080)?;
    let mut pixeles = vec![[0u8; 4]; 1920 * 1080];
    let mut trazo = Trazo::crear(dimensiones);
    for (radio_px, cantidad) in [(8, 10000usize), (256, 1000)] {
        let mut tiempos = Vec::with_capacity(cantidad);
        for i in 0..cantidad + 100 {
            let paso = u32::try_from(i).map_err(|_| Error::DimensionInvalida)?;
            let muestra = Muestra {
                x: 256 + paso * 97 % 1408,
                y: 256 + paso * 53 % 568,
                radio_px,
            };
            trazo.interrumpir();
            let inicio = Instant::now();
            trazo.agregar(muestra, |y, a, b| {
                pixeles[y * 1920 + a..=y * 1920 + b].fill([16, 32, 64, 255]);
            })?;
            black_box(&pixeles);
            let ns = inicio.elapsed().as_nanos();
            if i >= 100 {
                tiempos.push(ns);
            }
        }
        tiempos.sort_unstable();
        println!(
            "Radio {radio_px} px, n={cantidad}, p50/p95/p99 (ns) {:?}",
            [50, 95, 99].map(|p| tiempos[cantidad * p / 100 - 1])
        );
    }
    Ok(())
}
