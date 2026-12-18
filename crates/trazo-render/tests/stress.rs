#![forbid(unsafe_code)]
//! @file stress.rs
//! @brief Pruebas de estrés de composición por franjas, cebolla y deformación.

use trazo_core::{
    AccionCapa, Deformacion, Dimensiones, Documento, Editor, Error, MAX_PISTAS, ModoMezcla,
    SinCompresion, TipoDeformacion,
};
use trazo_render::{Cebolla, MotorCpu};

#[test]
fn estres_ocho_pistas_cebolla_y_franjas_equivalentes() -> Result<(), Error> {
    let dim = Dimensiones::crear(256, 160)?;
    let doc = Documento::crear(dim);
    let f0 = doc.primero();
    let mut e = Editor::crear(doc, SinCompresion, 4 << 20);
    // Construir 8 pistas con 3 fotogramas cada una, capas con mezcla, recorte y pose.
    let pose = Deformacion::crear(
        dim,
        TipoDeformacion::Malla {
            columnas: 2,
            filas: 2,
            bicubica: false,
        },
    )?
    .mover(&[4], [12, -8])?;

    let mut pistas = vec![f0];
    for _ in 1..MAX_PISTAS {
        pistas.push(e.crear_pista(f0)?);
    }
    for (p_idx, &base) in pistas.iter().enumerate() {
        let color = [
            ((p_idx * 37) % 255) as u8,
            ((p_idx * 73 + 40) % 255) as u8,
            ((p_idx * 19 + 120) % 255) as u8,
            200,
        ];
        e.trazar(
            base,
            (10..80).flat_map(|y| (10..80).map(move |x| (x + p_idx as u32 * 8, y, color))),
        )?;
        e.cambiar_capa(base, AccionCapa::Crear)?;
        e.trazar(
            base,
            (20..70).flat_map(|y| (20..70).map(move |x| (x, y, [255, 255, 255, 128]))),
        )?;
        e.cambiar_capa(base, AccionCapa::CambiarModo(ModoMezcla::Multiplicar))?;
        e.cambiar_capa(base, AccionCapa::AlternarRecorte)?;
        if p_idx % 2 == 0 {
            e.cambiar_capa(base, AccionCapa::Deformar(Some(pose.clone())))?;
        }
        let f1 = e.duplicar_fotograma(base)?;
        let _f2 = e.duplicar_fotograma(f1)?;
    }

    let doc = e.documento();
    let cebolla = Cebolla {
        anteriores: 2,
        futuros: 2,
    };
    let completo = MotorCpu.presentar_tiempo(doc, 1, None, [0, 0], [256, 160], cebolla)?;
    // Verificar que componer por recortes arbitrarios (incluyendo franjas no alineadas a 32)
    // produce exactamente los mismos píxeles bit a bit.
    for (y0, alto) in [(0, 32), (32, 32), (64, 32), (96, 32), (128, 32), (17, 45)] {
        let parcial = MotorCpu.presentar_tiempo(doc, 1, None, [0, y0], [256, alto], cebolla)?;
        assert_eq!(
            parcial.as_slice(),
            &completo[y0 * 256..(y0 + alto) * 256],
            "diferencia en franja y={y0}, alto={alto}"
        );
    }
    Ok(())
}

#[test]
fn rechazar_franjas_fuera_del_lienzo_antes_de_reservar() -> Result<(), Error> {
    let doc = Documento::crear(Dimensiones::crear(64, 64)?);
    let id = doc.primero();
    let mut editor = Editor::crear(doc, SinCompresion, 4096);
    editor.crear_pista(id)?;
    let doc = editor.documento();
    let tamano = [1, usize::MAX];
    assert_eq!(
        MotorCpu.componer_pistas(doc, 0, None, [0, 0], tamano),
        Err(Error::LongitudInvalida)
    );
    assert_eq!(
        MotorCpu.presentar_tiempo(doc, 0, None, [0, 0], tamano, Cebolla::default()),
        Err(Error::LongitudInvalida)
    );
    Ok(())
}
