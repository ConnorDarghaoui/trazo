#![forbid(unsafe_code)]
//! @file playback.rs
//! @brief Composición temporal con 1440 fotogramas compartidos.

use std::hint::black_box;
use std::time::Instant;

use trazo_core::{Dimensiones, Documento, Error};
use trazo_render::{MotorCpu, aplicar_cebolla};

const CANTIDAD: usize = 1440;

fn medir_camino_libre() -> Result<(), Error> {
    use trazo_core::{
        AccionCapa, Camino, Editor, Interpolacion, Movimiento, RutaLibre, SinCompresion,
    };
    let mut e = Editor::crear(
        Documento::crear(Dimensiones::crear(512, 320)?),
        SinCompresion,
        1 << 20,
    );
    let id = e.documento().primero();
    e.trazar(id, [(160, 160, [80, 90, 200, 255])])?;
    let puntos: Vec<_> = (0..256).map(|i| [i, (i * 7) % 20]).collect();
    let m = Movimiento::crear(
        0,
        1439,
        Camino::Libre(RutaLibre::crear(&puntos)?),
        Interpolacion::Lineal,
    )?;
    e.cambiar_capa(id, AccionCapa::Enlazar(Some(m.clone())))?;
    let doc = e.documento();
    assert_eq!(doc.contar_fotogramas(), 1);
    assert_eq!(doc.duracion_reproduccion(), CANTIDAD);
    let mut tiempos = [0; CANTIDAD];
    let mut evaluacion = [0; CANTIDAD];
    black_box(MotorCpu.componer_pistas(doc, 0, None, [0, 0], [512, 320])?);
    for (i, t) in tiempos.iter_mut().enumerate() {
        let inicio = Instant::now();
        let [x, y] =
            black_box(m.desplazamiento(black_box(i as u32))).ok_or(Error::DatosInvalidos)?;
        evaluacion[i] = inicio.elapsed().as_nanos();
        let inicio = Instant::now();
        let raster = MotorCpu.componer_pistas(doc, i, None, [0, 0], [512, 320])?;
        *t = inicio.elapsed().as_micros();
        assert_eq!(
            raster[(160 + y as usize) * 512 + 160 + x as usize],
            [80, 90, 200, 255]
        );
        black_box(raster);
    }
    tiempos.sort_unstable();
    evaluacion.sort_unstable();
    println!(
        "Libre 256 vértices, 1440 tiempos, 1 dibujo: evaluación p50/p95/p99 (ns) {:?}",
        [719, 1367, 1425].map(|i| evaluacion[i])
    );
    println!(
        "Libre compuesto p50/p95/p99 (µs) {:?}",
        [719, 1367, 1425].map(|i| tiempos[i])
    );
    Ok(())
}

fn main() -> Result<(), Error> {
    let mut doc = Documento::crear(Dimensiones::crear(512, 320)?);
    let inicial = doc.primero();
    let capa = doc.editar_capa(inicial)?;
    for y in 0..128 {
        for x in 0..128 {
            capa.escribir_pixel(x, y, [40, 90, 200, 128])?;
        }
    }
    for _ in 1..CANTIDAD {
        doc.duplicar_fotograma(inicial)?;
    }
    for recorrido in [false, true] {
        let mut muestras = [0; 1001];
        for t in &mut muestras {
            let inicio = Instant::now();
            let rango = black_box(CANTIDAD - 18..CANTIDAD);
            if recorrido {
                for id in doc.recorrer_pista(0, rango) {
                    black_box(id);
                }
            } else {
                for i in rango {
                    black_box(doc.en_tiempo(0, i));
                }
            }
            *t = inicio.elapsed().as_nanos();
        }
        muestras.sort_unstable();
        println!(
            "18 columnas, recorrido {recorrido}, p50/p95/p99 (ns) {}/{}/{}",
            muestras[500], muestras[950], muestras[990]
        );
    }
    let componer = |i| MotorCpu.componer_pistas(&doc, i, None, [0, 0], [512, 320]);
    let miniatura = MotorCpu.miniatura(doc.capas(inicial)?, 0)?;
    println!(
        "Miniatura {} bytes, caché de 64 imágenes {} bytes",
        miniatura.capacity() * 4,
        miniatura.capacity() * 4 * 64
    );
    for (cebolla, franjas) in [(false, false), (true, false), (true, true)] {
        let mostrar = |i: usize| -> Result<(), Error> {
            let actual = if franjas {
                MotorCpu.presentar_tiempo(
                    &doc,
                    i,
                    None,
                    [0, 0],
                    [512, 320],
                    trazo_render::Cebolla {
                        anteriores: 1,
                        futuros: 0,
                    },
                )?
            } else {
                let mut actual = componer(i)?;
                if cebolla && i > 0 {
                    aplicar_cebolla(&mut actual, &componer(i - 1)?)?;
                }
                actual
            };
            black_box(actual);
            Ok(())
        };
        mostrar(1)?;
        let mut tiempos = [0; CANTIDAD];
        for (i, t) in tiempos.iter_mut().enumerate() {
            let inicio = Instant::now();
            mostrar(i)?;
            *t = inicio.elapsed().as_micros();
        }
        tiempos.sort_unstable();
        println!(
            "Cebolla {cebolla}, franjas {franjas} p50/p95/p99 (µs) {}/{}/{}",
            tiempos[719], tiempos[1367], tiempos[1425]
        );
    }
    medir_camino_libre()
}
