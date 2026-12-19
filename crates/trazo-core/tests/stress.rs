#![forbid(unsafe_code)]
//! @file stress.rs
//! @brief Pruebas de estrés de memoria acotada, interpolación y máscaras.

use trazo_core::{
    AccionCapa, Deformacion, Dimensiones, Documento, Editor, Error, Interpolacion, MAX_FOTOGRAMAS,
    Mascara, SinCompresion, TipoDeformacion, Trayectoria,
};

#[test]
fn estres_1440_fotogramas_comparten_bloques_en_kib() -> Result<(), Error> {
    let dim = Dimensiones::crear(512, 320)?;
    let doc = Documento::crear(dim);
    let primero = doc.primero();
    let mut editor = Editor::crear(doc, SinCompresion, 1 << 20);
    // Pinta 4 píxeles en 4 bloques distintos (256 KiB en total, compartidos por Arc).
    editor.trazar(
        primero,
        [
            (10, 10, [255, 0, 0, 255]),
            (200, 10, [0, 255, 0, 255]),
            (10, 200, [0, 0, 255, 255]),
            (200, 200, [255, 255, 0, 255]),
        ],
    )?;
    for _ in 1..MAX_FOTOGRAMAS {
        editor.duplicar_fotograma(primero)?;
    }
    let doc = editor.documento();
    assert_eq!(doc.contar_fotogramas(), MAX_FOTOGRAMAS);
    // Cada fotograma referencia los mismos 4 bloques; el historial completo sigue en KiB (< 512 KiB).
    assert!(editor.memoria_bytes() < 512 * 1024);
    let ultimo = doc.fotograma(MAX_FOTOGRAMAS - 1)?;
    assert_eq!(doc.obtener_capa(ultimo)?.contar_bloques(), 4);
    assert_eq!(
        doc.obtener_capa(ultimo)?.leer_pixel(200, 200)?,
        [255, 255, 0, 255]
    );
    Ok(())
}

#[test]
fn estres_interpolacion_todas_curvas_y_trayectorias() -> Result<(), Error> {
    let dim = Dimensiones::crear(512, 320)?;
    let curvas = [
        Interpolacion::Lineal,
        Interpolacion::Suave,
        Interpolacion::Acelerar,
        Interpolacion::Frenar,
        Interpolacion::Bezier(0, 100),
        Interpolacion::Bezier(25, 75),
        Interpolacion::Bezier(100, 0),
        Interpolacion::CatmullRom,
        Interpolacion::Giro,
    ];
    let trayectorias = [
        Trayectoria::Lineal,
        Trayectoria::Circular(-270),
        Trayectoria::Circular(-90),
        Trayectoria::Circular(0),
        Trayectoria::Circular(90),
        Trayectoria::Circular(180),
        Trayectoria::Circular(270),
        Trayectoria::Giro,
        Trayectoria::CatmullRom,
    ];
    let tipos = [
        TipoDeformacion::Malla {
            columnas: 1,
            filas: 1,
            bicubica: false,
        },
        TipoDeformacion::Malla {
            columnas: 2,
            filas: 2,
            bicubica: false,
        },
        TipoDeformacion::Malla {
            columnas: 4,
            filas: 4,
            bicubica: true,
        },
        TipoDeformacion::Curva { radio: 100 },
    ];
    for tipo in tipos {
        let a = Deformacion::crear(dim, tipo)?;
        let indices: Vec<usize> = (0..a.cambios().len()).collect();
        let b = a.mover(&indices, [40, -20])?;
        let ant = a.mover(&indices, [-30, 10])?;
        let pos = b.mover(&indices, [25, 30])?;
        for curva in curvas {
            for trayectoria in trayectorias {
                assert_eq!(
                    curva.pose_con_trayectoria(&a, &b, 0.0, trayectoria, Some(&ant), Some(&pos))?,
                    a
                );
                assert_eq!(
                    curva.pose_con_trayectoria(&a, &b, 1.0, trayectoria, Some(&ant), Some(&pos))?,
                    b
                );
                for paso in 1..20 {
                    let t = f64::from(paso) / 20.0;
                    let p = curva.pose_con_trayectoria(
                        &a,
                        &b,
                        t,
                        trayectoria,
                        Some(&ant),
                        Some(&pos),
                    )?;
                    assert_eq!(p.cambios().len(), a.cambios().len());
                }
            }
        }
    }
    // Verificar que un arco circular que desborda i16 devuelve DatosInvalidos y nunca pánico.
    let base = Deformacion::crear(
        dim,
        TipoDeformacion::Malla {
            columnas: 1,
            filas: 1,
            bicubica: false,
        },
    )?;
    let p_izq = base.mover(&[0, 1, 2, 3], [-15_000, 0])?;
    let p_der = base.mover(&[0, 1, 2, 3], [15_000, 0])?;
    assert_eq!(
        Interpolacion::Lineal.pose_con_trayectoria(
            &p_izq,
            &p_der,
            0.5,
            Trayectoria::Circular(270),
            None,
            None,
        ),
        Err(Error::DatosInvalidos)
    );
    Ok(())
}

#[test]
fn estres_mascara_lazo_bordes_y_4096_vertices() -> Result<(), Error> {
    let dim = Dimensiones::crear(512, 320)?;
    let w = dim.ancho_px() - 1;
    let h = dim.alto_px() - 1;
    // Polígono tocando los 4 bordes exactos del lienzo.
    let borde = Mascara::seleccionar(dim, &[(0, 0), (w, 0), (w, h), (0, h)])?;
    assert!(borde.memoria_bytes() <= 21 * 1024);
    assert!(borde.contiene((0, 0)));
    assert!(borde.contiene((w / 2, h / 2)));

    // Polígono de 4096 vértices (límite máximo permitido) en círculo inscrito.
    let mut vertices = Vec::with_capacity(4096);
    for i in 0..4096 {
        let ang = (i as f64 / 4096.0) * std::f64::consts::TAU;
        let x = (256.0 + 255.0 * ang.cos()).round().clamp(0.0, f64::from(w)) as u32;
        let y = (160.0 + 159.0 * ang.sin()).round().clamp(0.0, f64::from(h)) as u32;
        vertices.push((x, y));
    }
    let circulo = Mascara::seleccionar(dim, &vertices)?;
    assert!(circulo.memoria_bytes() <= 21 * 1024);
    assert!(circulo.contiene((256, 160)));
    assert!(!circulo.contiene((0, 0)));

    // Verificar también que aplicar pose y deshacer 100 veces no filtra memoria en el historial.
    let doc = Documento::crear(dim);
    let f0 = doc.primero();
    let mut e = Editor::crear(doc, SinCompresion, 256 * 1024);
    let pose = Deformacion::crear(dim, TipoDeformacion::Curva { radio: 100 })?;
    for paso in 0..100i16 {
        e.cambiar_capa(
            f0,
            AccionCapa::Deformar(Some(pose.mover(&[1], [0, paso % 30])?)),
        )?;
    }
    assert!(e.memoria_bytes() <= 256 * 1024);
    Ok(())
}

#[test]
fn contrastar_ediciones_y_errores_con_historial_denso() -> Result<(), Error> {
    let d = Dimensiones::crear(16, 16)?;
    let mut e = Editor::crear(Documento::crear(d), SinCompresion, 64 << 20);
    let id = e.documento().primero();
    let mut estados = vec![[[0; 4]; 256]];
    let mut cursor = 0usize;
    let mut semilla = 43u32;
    for _ in 0..800 {
        semilla = semilla.wrapping_mul(1664525).wrapping_add(1013904223);
        let indice = ((semilla >> 16) & 255) as usize;
        let (x, y) = ((indice % 16) as u32, (indice / 16) as u32);
        match (semilla >> 28) & 7 {
            0 => {
                assert_eq!(e.deshacer()?, cursor != 0);
                cursor = cursor.saturating_sub(1);
            }
            1 => {
                let puede = cursor + 1 < estados.len();
                assert_eq!(e.rehacer()?, puede);
                cursor += usize::from(puede);
            }
            2 => {
                assert_eq!(
                    e.trazar(id, [(x, y, [1; 4]), (16, y, [1; 4])]),
                    Err(Error::FueraDelLienzo)
                );
            }
            modo => {
                let color = if modo == 3 {
                    [0; 4]
                } else {
                    [semilla as u8, modo as u8, 91, 255]
                };
                let mut esperado = estados[cursor];
                let cambio = esperado[indice] != color;
                assert_eq!(e.trazar(id, [(x, y, color)])?, cambio);
                if cambio {
                    esperado[indice] = color;
                    cursor += 1;
                    estados.truncate(cursor);
                    estados.push(esperado);
                }
            }
        }
        let capa = e.documento().obtener_capa(id)?;
        for (i, esperado) in estados[cursor].iter().enumerate() {
            assert_eq!(
                capa.leer_pixel((i % 16) as u32, (i / 16) as u32)?,
                *esperado
            );
        }
    }
    Ok(())
}
