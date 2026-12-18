#![forbid(unsafe_code)]
//! @file warp.rs
//! @brief Malla 12 por 12 sobre un lienzo 4K disperso.

use std::hint::black_box;
use std::time::Instant;

use trazo_core::{Capa, Deformacion, Dimensiones, Error, TipoDeformacion};
use trazo_render::MotorCpu;

fn main() -> Result<(), Error> {
    let d = Dimensiones::crear(3840, 2160)?;
    let mut capa = Capa::crear(d);
    capa.escribir_pixel(1920, 1080, [255; 4])?;
    for bicubica in [false, true] {
        let p = Deformacion::crear(
            d,
            TipoDeformacion::Malla {
                columnas: 12,
                filas: 12,
                bicubica,
            },
        )?
        .mover(&[84], [30, 20])?;
        let evaluar = || MotorCpu.deformar(&capa, &p, [0, 0], [3840, 2160]);
        let salida = evaluar()?;
        assert_eq!(salida[1100 * 3840 + 1950], [255; 4]);
        drop(salida);
        let mut tiempos = [0; 100];
        for t in &mut tiempos {
            let inicio = Instant::now();
            black_box(evaluar()?);
            *t = inicio.elapsed().as_micros();
        }
        tiempos.sort();
        println!(
            "bicubica={bicubica} controles={} B p50={} p95={} p99={} us",
            size_of_val(p.cambios()),
            tiempos[49],
            tiempos[94],
            tiempos[98]
        );
    }
    Ok(())
}
