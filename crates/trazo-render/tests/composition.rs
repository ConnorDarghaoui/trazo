#![forbid(unsafe_code)]
//! @file composition.rs
//! @brief Pruebas de composición CPU por capas y regiones.

use trazo_core::{Capa, Dimensiones, Error};
use trazo_render::MotorCpu;

#[test]
fn respetar_orden_alfa_y_bordes() -> Result<(), Error> {
    let dimensiones = Dimensiones::crear(129, 2)?;
    let mut base = Capa::crear(dimensiones);
    let mut frente = Capa::crear(dimensiones);
    for x in [127, 128] {
        base.escribir_pixel(x, 1, [255, 0, 0, 128])?;
        frente.escribir_pixel(x, 1, [0, 0, 255, 128])?;
    }
    frente.escribir_pixel(0, 0, [9, 8, 7, 255])?;
    let mut salida = [[1; 4]; 258];
    MotorCpu.componer(&[&base, &frente], &mut salida)?;
    assert_eq!(salida[0], [9, 8, 7, 255]);
    assert!(salida[1..256].iter().all(|p| *p == [0; 4]));
    assert_eq!(salida[256..], [[85, 0, 170, 192]; 2]);
    MotorCpu.componer(&[&frente, &base], &mut salida)?;
    assert_eq!(salida[257], [170, 0, 85, 192]);
    Ok(())
}

#[test]
fn validar_antes_de_escribir() -> Result<(), Error> {
    let a = Capa::crear(Dimensiones::crear(2, 1)?);
    let b = Capa::crear(Dimensiones::crear(1, 2)?);
    let mut salida = [[1; 4]; 2];
    for capas in [&[][..], &[&a, &b], &[&a, &a, &b]] {
        assert!(MotorCpu.componer(capas, &mut salida).is_err());
    }
    assert!(MotorCpu.componer(&[&a], &mut salida[..1]).is_err());
    assert_eq!(salida, [[1; 4]; 2]);
    Ok(())
}

#[test]
fn mostrar_capa_inferior_al_borrar_y_aplicar_opacidad() -> Result<(), Error> {
    use trazo_core::{Capas, EntradaCapa, IdCapa};
    let dimensiones = Dimensiones::crear(129, 2)?;
    let mut fondo = Capa::crear(dimensiones);
    fondo.escribir_pixel(128, 1, [255, 0, 0, 255])?;
    let mut c2 = EntradaCapa::nueva(IdCapa(3), Capa::crear(dimensiones));
    c2.opacidad = 128;
    let mut c3 = EntradaCapa::nueva(IdCapa(1), fondo.clone());
    c3.visible = false;
    let capas = Capas::reconstruir(
        vec![EntradaCapa::nueva(IdCapa(2), fondo), c2, c3],
        IdCapa(3),
    )?;
    let mut previa = [[0; 4]; 258];
    assert_eq!(
        MotorCpu.componer_region(&capas, &previa, [128, 1], [1, 1])?,
        [[255, 0, 0, 255]]
    );
    previa[257] = [0, 0, 255, 255];
    assert_eq!(
        MotorCpu.componer_region(&capas, &previa, [127, 1], [2, 1])?,
        [[0; 4], [127, 0, 128, 255]]
    );
    assert!(
        MotorCpu
            .componer_region(&capas, &previa, [usize::MAX, 0], [2, 1])
            .is_err()
    );
    Ok(())
}

#[test]
fn comparar_recortes_con_composicion_completa() -> Result<(), Error> {
    use trazo_core::{Capas, EntradaCapa, IdCapa};
    let dimensiones = Dimensiones::crear(259, 131)?;
    let mut base = Capa::crear(dimensiones);
    let mut activa = Capa::crear(dimensiones);
    let mut frente = Capa::crear(dimensiones);
    let mut previa = vec![[0; 4]; 259 * 131];
    for y in 0..131 {
        for x in 0..259 {
            if x < 128 || y >= 128 {
                base.escribir_pixel(x, y, [21, 34, 55, 200])?;
            }
            if (x + y) % 3 == 0 {
                let pixel = [90, 80, 70, 127];
                activa.escribir_pixel(x, y, pixel)?;
                previa[usize::try_from(y * 259 + x).map_err(|_| Error::DimensionInvalida)?] = pixel;
            }
            if x >= 128 {
                frente.escribir_pixel(x, y, [0, 255, 0, 128])?;
            }
        }
    }
    let mut referencia = vec![[0; 4]; previa.len()];
    MotorCpu.componer(&[&base, &activa, &frente], &mut referencia)?;
    let capas = Capas::reconstruir(
        [base, Capa::crear(dimensiones), frente]
            .into_iter()
            .zip(1..)
            .map(|(pixeles, id)| EntradaCapa::nueva(IdCapa(id), pixeles))
            .collect(),
        IdCapa(2),
    )?;
    for (origen, tamano) in [
        ([0, 0], [259, 131]),
        ([125, 126], [134, 5]),
        ([256, 0], [3, 1]),
        ([1, 129], [3, 2]),
    ] {
        let [x, y] = origen;
        let [ancho, alto] = tamano;
        let resultado = MotorCpu.componer_region(&capas, &previa, origen, tamano)?;
        for fila in 0..alto {
            let inicio = (y + fila) * 259 + x;
            assert_eq!(
                &resultado[fila * ancho..(fila + 1) * ancho],
                &referencia[inicio..inicio + ancho]
            );
        }
    }
    Ok(())
}

#[test]
fn aplicar_modos_de_mezcla_y_mascara_de_recorte() -> Result<(), Error> {
    use trazo_core::{Capas, EntradaCapa, IdCapa, ModoMezcla};
    let dimensiones = Dimensiones::crear(3, 1)?;
    let mut base = Capa::crear(dimensiones);
    base.escribir_pixel(0, 0, [200, 100, 50, 255])?;
    base.escribir_pixel(1, 0, [200, 100, 50, 128])?;
    // (2, 0) queda transparente para comprobar el recorte.

    let previa = [[128, 200, 100, 255]; 3];
    let casos = [
        (ModoMezcla::Multiplicar, [100, 78, 20, 255]),
        (ModoMezcla::Trama, [228, 222, 130, 255]),
        (ModoMezcla::Superponer, [200, 157, 39, 255]),
        (ModoMezcla::Oscurecer, [128, 100, 50, 255]),
        (ModoMezcla::Aclarar, [200, 200, 100, 255]),
        (ModoMezcla::Diferencia, [72, 100, 50, 255]),
        (ModoMezcla::Exclusion, [127, 143, 111, 255]),
    ];
    for (modo, esperado) in casos {
        let mut superior = EntradaCapa::nueva(IdCapa(2), Capa::crear(dimensiones));
        superior.modo = modo;
        superior.recortar = true;
        let capas = Capas::reconstruir(
            vec![EntradaCapa::nueva(IdCapa(1), base.clone()), superior],
            IdCapa(2),
        )?;
        let resultado = MotorCpu.componer_region(&capas, &previa, [0, 0], [3, 1])?;
        assert_eq!(resultado[0], esperado, "modo {modo:?}");
        // Sobre píxel semitransparente de la base, el recorte atenúa el alfa de la capa superior.
        assert!(resultado[1][3] < 255 && resultado[1][3] > 128);
        // Sobre píxel transparente de la base, la capa recortada queda completamente invisible.
        assert_eq!(resultado[2], [0, 0, 0, 0]);
    }
    Ok(())
}

#[test]
fn respetar_exposicion_y_separar_la_cebolla() -> Result<(), Error> {
    use trazo_core::{Capas, EntradaCapa, Exposicion, IdCapa};
    let d = Dimensiones::crear(2, 1)?;
    let mut capa = Capa::crear(d);
    capa.escribir_pixel(0, 0, [255; 4])?;
    capa.escribir_pixel(1, 0, [255; 4])?;
    let mut entrada = EntradaCapa::nueva(IdCapa(1), capa);
    entrada.exposicion = Some(Exposicion::crear(0, 0)?);
    let capas = Capas::reconstruir(vec![entrada], IdCapa(1))?;
    let antes = MotorCpu.componer_fotograma(&capas, None, 0, [0, 0], [2, 1])?;
    let mut ahora = MotorCpu.componer_fotograma(&capas, None, 1, [0, 0], [2, 1])?;
    assert_eq!(ahora, [[0; 4]; 2]);
    ahora[1] = [255, 0, 0, 255];
    trazo_render::aplicar_cebolla(&mut ahora, &antes)?;
    assert_eq!(ahora, [[78, 136, 240, 85], [255, 0, 0, 255]]);
    assert_eq!(antes, [[255; 4]; 2]);
    Ok(())
}

#[test]
fn componer_pistas_sin_rellenar_espacios() -> Result<(), Error> {
    use trazo_core::{Documento, Editor, Marca, SinCompresion};
    let doc = Documento::crear(Dimensiones::crear(512, 320)?);
    let id = doc.primero();
    let mut e = Editor::crear(doc, SinCompresion, 1024 * 1024);
    e.trazar(id, [(0, 0, [255, 0, 0, 255])])?;
    e.cambiar_marca(
        id,
        Marca {
            espacio: 2,
            ..Marca::default()
        },
    )?;
    let otro = e.crear_pista(id)?;
    e.trazar(otro, [(0, 0, [0, 0, 255, 128])])?;
    let componer = |doc: &Documento, t| MotorCpu.componer_pistas(doc, t, None, [0, 0], [1, 1]);
    assert_eq!(componer(e.documento(), 0)?, [[127, 0, 128, 255]]);
    assert_eq!(componer(e.documento(), 1)?, [[0; 4]]);
    let miniatura = MotorCpu.miniatura(e.documento().capas(id)?, 0)?;
    assert_eq!(miniatura.len(), 640);
    assert_eq!(miniatura[0], [255, 0, 0, 1]);
    e.cambiar_marca(
        otro,
        Marca {
            pista: 1,
            oculta: true,
            ..Marca::default()
        },
    )?;
    assert_eq!(componer(e.documento(), 0)?, [[255, 0, 0, 255]]);
    Ok(())
}

#[test]
fn componer_cebolla_por_franjas_sin_costuras() -> Result<(), Error> {
    use trazo_core::{Documento, Editor, SinCompresion};
    let doc = Documento::crear(Dimensiones::crear(512, 320)?);
    let id = doc.primero();
    let mut e = Editor::crear(doc, SinCompresion, 1024 * 1024);
    e.trazar(id, (0..320).map(|y| (128, y, [40, 90, 200, 128])))?;
    let segundo = e.crear_fotograma(id)?;
    e.trazar(
        segundo,
        (0..320).step_by(3).map(|y| (128, y, [120, 32, 90, 160])),
    )?;
    let doc = e.documento();
    let origen = [127, 31];
    let tamano = [3, 289];
    let mut referencia = MotorCpu.componer_pistas(doc, 1, None, origen, tamano)?;
    let anterior = MotorCpu.componer_pistas(doc, 0, None, origen, tamano)?;
    trazo_render::aplicar_cebolla(&mut referencia, &anterior)?;
    assert_eq!(
        MotorCpu.presentar_tiempo(
            doc,
            1,
            None,
            origen,
            tamano,
            trazo_render::Cebolla {
                anteriores: 1,
                futuros: 0
            }
        )?,
        referencia
    );
    Ok(())
}

#[test]
fn distinguir_pasado_y_futuro_sin_contaminar_la_exportacion() -> Result<(), Error> {
    use trazo_core::Documento;
    use trazo_render::Cebolla;
    let mut doc = Documento::crear(Dimensiones::crear(3, 1)?);
    let pasado = doc.primero();
    let actual = doc.duplicar_fotograma(pasado)?;
    let futuro = doc.duplicar_fotograma(actual)?;
    doc.editar_capa(pasado)?.escribir_pixel(0, 0, [255; 4])?;
    doc.editar_capa(actual)?.escribir_pixel(1, 0, [255; 4])?;
    doc.editar_capa(futuro)?.escribir_pixel(2, 0, [255; 4])?;
    assert_eq!(
        MotorCpu.presentar_tiempo(
            &doc,
            1,
            None,
            [0, 0],
            [3, 1],
            Cebolla {
                anteriores: 4,
                futuros: 4
            }
        )?,
        [[78, 136, 240, 85], [255; 4], [255, 160, 80, 85]]
    );
    assert_eq!(
        MotorCpu.componer_pistas(&doc, 1, None, [0, 0], [3, 1])?,
        [[0; 4], [255; 4], [0; 4]]
    );
    assert_eq!(
        MotorCpu.presentar_tiempo(
            &doc,
            0,
            None,
            [0, 0],
            [3, 1],
            Cebolla {
                anteriores: 0,
                futuros: 2
            }
        )?[2],
        [255, 160, 80, 42]
    );
    Ok(())
}
