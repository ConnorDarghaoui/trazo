#![forbid(unsafe_code)]
//! @file composition.rs
//! @brief Referencia de rendimiento de composición CPU multicapa.

use std::hint::black_box;
use std::time::Instant;

use trazo_core::{Capa, Capas, Dimensiones, EntradaCapa, Error, IdCapa};
use trazo_render::MotorCpu;

fn medir_regiones() -> Result<(), Error> {
    let dimensiones = Dimensiones::crear(512, 320)?;
    let mut lista = Vec::new();
    for i in 0..16 {
        let mut pixeles = Capa::crear(dimensiones);
        for y in 0..64 {
            for x in 0..64 {
                pixeles.escribir_pixel(x + 27 * i, y + 15 * i, [50, 120, 210, 128])?;
            }
        }
        let mut entrada = EntradaCapa::nueva(IdCapa(i + 1), pixeles);
        entrada.opacidad = 200;
        lista.push(entrada);
    }
    let capas = Capas::reconstruir(lista, IdCapa(16))?;
    let previa = vec![[50, 120, 210, 128]; 512 * 320];
    for (origen, tamano) in [([120, 120], [16, 16]), ([0, 0], [512, 320])] {
        let componer = || MotorCpu.componer_region(&capas, black_box(&previa), origen, tamano);
        black_box(componer()?);
        let mut tiempos = [0; 100];
        for tiempo in &mut tiempos {
            let inicio = Instant::now();
            black_box(componer()?);
            *tiempo = inicio.elapsed().as_nanos();
        }
        tiempos.sort_unstable();
        println!(
            "16 capas, {tamano:?}, p50/p95/p99 (ns) {}/{}/{}",
            tiempos[49], tiempos[94], tiempos[98]
        );
    }
    Ok(())
}

fn main() -> Result<(), Error> {
    medir_regiones()?;
    let dimensiones = Dimensiones::crear(1920, 1080)?;
    let mut salida = vec![[0; 4]; 1920 * 1080];
    for (lado, estilo) in [
        (0, "plano"),
        (128, "plano"),
        (512, "plano"),
        (512, "capas"),
        (512u32, "textura"),
    ] {
        let mut capas = Vec::new();
        for i in 0..50 {
            let mut capa = Capa::crear(dimensiones);
            let color = if estilo == "capas" {
                [(i * 5) as u8, 120, 210, 128]
            } else {
                [50, 120, 210, 128]
            };
            for y in 0..lado {
                for x in 0..lado {
                    let color = if estilo == "textura" {
                        let n = (x + 512 * y + i * 262144)
                            .wrapping_mul(2654435761u32)
                            .to_le_bytes();
                        [n[0], n[1], n[2], n[3]]
                    } else {
                        color
                    };
                    capa.escribir_pixel((x + i * 97) % 1920, (y + i * 53) % 1080, color)?;
                }
            }
            capas.push(capa);
        }
        let referencias = capas.iter().collect::<Vec<_>>();
        MotorCpu.componer(&referencias, &mut salida)?;
        let mut tiempos = [0; 100];
        for tiempo in &mut tiempos {
            let inicio = Instant::now();
            MotorCpu.componer(&referencias, black_box(&mut salida))?;
            *tiempo = inicio.elapsed().as_micros();
        }
        tiempos.sort_unstable();
        println!(
            "50 capas, lado {lado}, {estilo}, p50/p95/p99 (µs) {}/{}/{}",
            tiempos[49], tiempos[94], tiempos[98]
        );
    }
    Ok(())
}
