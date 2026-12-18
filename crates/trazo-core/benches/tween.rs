#![forbid(unsafe_code)]
//! @file tween.rs
//! @brief Coste de evaluar una pose y registrar un lote sin rasterizar.

use std::hint::black_box;
use std::time::Instant;

use trazo_core::{
    AccionCapa, Deformacion, Dimensiones, Documento, Editor, Error, Interpolacion, SinCompresion,
    TipoDeformacion,
};

fn main() -> Result<(), Error> {
    let d = Dimensiones::crear(3840, 2160)?;
    let a = Deformacion::crear(
        d,
        TipoDeformacion::Malla {
            columnas: 12,
            filas: 12,
            bicubica: true,
        },
    )?;
    let b = a.mover(&[84], [80, 40])?;
    let curva = Interpolacion::Suave;
    black_box(curva.pose(&a, &b, 0.5)?);
    let mut tiempos = [0; 100];
    for (i, tiempo) in tiempos.iter_mut().enumerate() {
        let reloj = Instant::now();
        black_box(curva.pose(&a, &b, (i + 1) as f64 / 101.)?);
        *tiempo = reloj.elapsed().as_micros();
    }
    tiempos.sort();
    let mut doc = Documento::crear(d);
    let inicio = doc.primero();
    doc.editar_capa(inicio)?
        .escribir_pixel(1920, 1080, [255; 4])?;
    let mut e = Editor::crear(doc, SinCompresion, 64 << 20);
    e.cambiar_capa(inicio, AccionCapa::Deformar(Some(a)))?;
    let fin = e.duplicar_fotograma(inicio)?;
    e.cambiar_capa(fin, AccionCapa::Deformar(Some(b)))?;
    let antes = e.memoria_bytes();
    let reloj = Instant::now();
    e.interpolar(inicio, fin, 1000, curva, false)?;
    println!(
        "pose us p50={} p95={} p99={} lote ms={} presupuesto B={}",
        tiempos[49],
        tiempos[94],
        tiempos[98],
        reloj.elapsed().as_millis(),
        e.memoria_bytes() - antes
    );
    assert_eq!(e.documento().posicion(fin)?, 1001);
    assert!(e.deshacer()?);
    assert_eq!(e.documento().posicion(fin)?, 1);
    Ok(())
}
