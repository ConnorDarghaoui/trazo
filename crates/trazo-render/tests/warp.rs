#![forbid(unsafe_code)]
//! @file warp.rs
//! @brief Geometría, costuras y rasterización reversible.

use trazo_core::{
    AccionCapa, Deformacion, Dimensiones, Documento, Editor, Error, SinCompresion, TipoDeformacion,
};
use trazo_render::MotorCpu;

#[test]
fn rechazar_pliegues_y_controles_invalidos() -> Result<(), Error> {
    let d = Dimensiones::crear(256, 128)?;
    let tipo = TipoDeformacion::Malla {
        columnas: 1,
        filas: 1,
        bicubica: false,
    };
    let p = Deformacion::crear(d, tipo)?;
    assert!(p.mover(&[0, 2], [256, 0]).is_err());
    assert!(p.mover(&[0, 0], [1, 0]).is_err());
    assert!(p.mover(&[4], [1, 0]).is_err());
    assert!(Deformacion::reconstruir(d, tipo, vec![]).is_err());
    assert!(Deformacion::crear(d, TipoDeformacion::Curva { radio: 0 }).is_err());
    Ok(())
}

#[test]
fn desplazar_sin_perder_original_y_deshacer() -> Result<(), Error> {
    let d = Dimensiones::crear(259, 131)?;
    let mut doc = Documento::crear(d);
    let id = doc.primero();
    let color = [180, 47, 89, 128];
    doc.editar_capa(id)?.escribir_pixel(127, 127, color)?;
    let mut editor = Editor::crear(doc, SinCompresion, 1 << 20);
    for bicubica in [false, true] {
        let tipo = TipoDeformacion::Malla {
            columnas: 12,
            filas: 12,
            bicubica,
        };
        let base = Deformacion::crear(d, tipo)?;
        let p = base.mover(&(0..169).collect::<Vec<_>>(), [1, 1])?;
        editor.cambiar_capa(id, AccionCapa::Deformar(Some(p.clone())))?;
        let capas = editor.documento().capas(id)?;
        assert_eq!(
            MotorCpu.componer_fotograma(capas, None, 0, [127, 127], [2, 2])?,
            [[0; 4], [0; 4], [0; 4], color]
        );
        let original = &capas.activa().pixeles;
        assert!(MotorCpu.rasterizar(original, &p, 0).is_err());
        let fija = MotorCpu.rasterizar(original, &p, 1 << 20)?;
        assert_eq!(fija.leer_pixel(128, 128)?, color);
        editor.cambiar_capa(id, AccionCapa::Rasterizar(fija))?;
        assert!(editor.documento().capas(id)?.activa().deformacion.is_none());
        assert!(editor.deshacer()?);
        assert_eq!(
            editor.documento().obtener_capa(id)?.leer_pixel(127, 127)?,
            color
        );
        assert_eq!(
            editor.documento().capas(id)?.activa().deformacion.as_ref(),
            Some(&p)
        );
        assert!(editor.rehacer()?);
        assert!(editor.deshacer()?);
        assert!(editor.deshacer()?);
    }
    Ok(())
}

#[test]
fn conservar_identidad_y_aislar_duplicado() -> Result<(), Error> {
    let d = Dimensiones::crear(513, 321)?;
    let mut doc = Documento::crear(d);
    let id = doc.primero();
    let capa = doc.editar_capa(id)?;
    for y in 0..321 {
        for x in 0..513 {
            if !(128..384).contains(&x) {
                capa.escribir_pixel(x, y, [x.to_le_bytes()[0], y.to_le_bytes()[0], 0, 255])?;
            }
        }
    }
    let pose = Deformacion::crear(d, TipoDeformacion::Curva { radio: 80 })?;
    assert!(MotorCpu.rasterizar(capa, &pose, 1 << 20)? == *capa);
    let mut editor = Editor::crear(doc, SinCompresion, 1 << 20);
    editor.cambiar_capa(id, AccionCapa::Deformar(Some(pose.clone())))?;
    assert!(editor.trazar(id, [(0, 0, [0; 4])]).is_err());
    let copia = editor.duplicar_fotograma(id)?;
    editor.cambiar_capa(copia, AccionCapa::Deformar(Some(pose.mover(&[1], [1, 3])?)))?;
    assert_eq!(
        editor.documento().capas(id)?.activa().deformacion.as_ref(),
        Some(&pose)
    );
    Ok(())
}

/// @brief Referencia directa sin paso incremental ni caché de bloques para validar equivalencia.
fn deformar_referencia(
    capa: &trazo_core::Capa,
    pose: &Deformacion,
) -> Result<Vec<trazo_core::Pixel>, Error> {
    let d = capa.dimensiones();
    let w = d.ancho_px() as usize;
    let h = d.alto_px() as usize;
    let mut salida = vec![[0u8; 4]; w * h];
    let (nx, ny, p) = pose.rejilla();
    let dx = w as f32 / nx as f32;
    let dy = h as f32 / ny as f32;
    let cruz = |[x, y]: [f32; 2], [u, v]: [f32; 2]| x * v - y * u;
    let restar = |a: [f32; 2], b: [f32; 2]| [a[0] - b[0], a[1] - b[1]];
    for j in 0..ny {
        for i in 0..nx {
            let k = j * (nx + 1) + i;
            for (a, b, c, u, v, s) in [
                (p[k], p[k + 1], p[k + nx + 1], i, j, 1.),
                (p[k + nx + 2], p[k + nx + 1], p[k + 1], i + 1, j + 1, -1.),
            ] {
                let min_x = (a[0].min(b[0]).min(c[0]) as usize).min(w);
                let max_x = (a[0].max(b[0]).max(c[0]).ceil() as usize).min(w);
                let min_y = (a[1].min(b[1]).min(c[1]) as usize).min(h);
                let max_y = (a[1].max(b[1]).max(c[1]).ceil() as usize).min(h);
                let ab = restar(b, a);
                let ac = restar(c, a);
                let area = cruz(ab, ac);
                for fila in min_y..max_y {
                    for col in min_x..max_x {
                        let ap = restar([col as f32 + 0.5, fila as f32 + 0.5], a);
                        let r = cruz(ap, ac) / area;
                        let t = cruz(ab, ap) / area;
                        if r >= -1e-5 && t >= -1e-5 && r + t <= 1.00001 {
                            let sx = (((u as f32 + s * r) * dx) as u32).min(d.ancho_px() - 1);
                            let sy = (((v as f32 + s * t) * dy) as u32).min(d.alto_px() - 1);
                            salida[fila * w + col] = capa.leer_pixel(sx, sy)?;
                        }
                    }
                }
            }
        }
    }
    Ok(salida)
}

#[test]
fn equivalencia_exacta_pixel_a_pixel_con_referencia() -> Result<(), Error> {
    let d = Dimensiones::crear(259, 131)?;
    let mut capa = trazo_core::Capa::crear(d);
    for y in 0..131 {
        for x in 0..259 {
            capa.escribir_pixel(
                x,
                y,
                [(x & 255) as u8, (y & 255) as u8, ((x ^ y) & 255) as u8, 255],
            )?;
        }
    }
    for tipo in [
        TipoDeformacion::Malla {
            columnas: 6,
            filas: 6,
            bicubica: false,
        },
        TipoDeformacion::Malla {
            columnas: 6,
            filas: 6,
            bicubica: true,
        },
        TipoDeformacion::Curva { radio: 75 },
    ] {
        let base = Deformacion::crear(d, tipo)?;
        let pose = match tipo {
            TipoDeformacion::Curva { .. } => base.mover(&[1], [17, -13])?,
            _ => base.mover(&[24], [19, -11])?,
        };
        let optimizado = MotorCpu.deformar(&capa, &pose, [0, 0], [259, 131])?;
        let referencia = deformar_referencia(&capa, &pose)?;
        let diferencias = optimizado
            .iter()
            .zip(&referencia)
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(diferencias, 0, "desviación de píxeles en {tipo:?}");
    }
    Ok(())
}

#[test]
fn deformar_por_franjas_conserva_cada_pixel() -> Result<(), Error> {
    let d = Dimensiones::crear(512, 320)?;
    let mut capa = trazo_core::Capa::crear(d);
    for y in 0u32..320 {
        for x in 0u32..512 {
            let [r, g, ..] = x.to_le_bytes();
            capa.escribir_pixel(x, y, [r, g, y.to_le_bytes()[0], 255])?;
        }
    }
    let pose = Deformacion::crear(
        d,
        TipoDeformacion::Malla {
            columnas: 1,
            filas: 1,
            bicubica: false,
        },
    )?
    .mover(&[0], [1, 0])?;
    let mut salida = Vec::with_capacity(24 * 320);
    let todo = MotorCpu.deformar(&capa, &pose, [0, 0], [512, 320])?;
    for x in (0..512).step_by(32) {
        MotorCpu.deformar_en(&capa, &pose, [x, 0], [32, 320], &mut salida)?;
        assert_eq!(salida.len(), 32 * 320);
        for (fila, completa) in salida.chunks(32).zip(todo.chunks(512)) {
            assert_eq!(fila, &completa[x..x + 32]);
        }
    }
    assert!(todo == deformar_referencia(&capa, &pose)?);
    Ok(())
}
