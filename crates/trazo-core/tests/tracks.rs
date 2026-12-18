#![forbid(unsafe_code)]
//! @file tracks.rs
//! @brief Identidad, grupos y huecos del montaje.

use trazo_core::{Dimensiones, Documento, Editor, Error, MAX_PISTAS, Marca, SinCompresion};

#[test]
fn desplazar_un_solo_canal_y_rehacer_grupo() -> Result<(), Error> {
    let doc = Documento::crear(Dimensiones::crear(16, 16)?);
    let primero = doc.primero();
    let mut editor = Editor::crear(doc, SinCompresion, 1024 * 1024);
    let segundo = editor.crear_fotograma(primero)?;
    let otro = editor.crear_pista(segundo)?;
    let tercero = editor.crear_fotograma(segundo)?;
    editor.cambiar_marca(
        primero,
        Marca {
            espacio: 4,
            ..Marca::default()
        },
    )?;
    editor.cambiar_marca(
        segundo,
        Marca {
            unir: true,
            ..Marca::default()
        },
    )?;
    let doc = editor.documento();
    assert_eq!(doc.grupo(segundo)?, 0..6);
    assert_eq!(doc.posicion(tercero)?, 6);
    assert_eq!(doc.posicion(otro)?, 0);
    assert_eq!(doc.en_tiempo(1, 0), Some(otro));
    assert_eq!(doc.en_tiempo(0, 4), None);
    assert_eq!(doc.en_tiempo(0, 5), Some(segundo));
    assert!(editor.deshacer()?);
    assert_eq!(editor.documento().grupo(segundo)?, 5..6);
    assert!(
        editor
            .cambiar_marca(
                primero,
                Marca {
                    espacio: 1439,
                    ..Marca::default()
                }
            )
            .is_err()
    );
    assert!(editor.rehacer()?);
    assert_eq!(editor.documento().grupo(primero)?, 0..6);
    Ok(())
}

#[test]
fn proteger_pistas_y_referencias_al_deshacer() -> Result<(), Error> {
    let doc = Documento::crear(Dimensiones::crear(1, 1)?);
    let id = doc.primero();
    let mut e = Editor::crear(doc, SinCompresion, 8192);
    let anterior = e.crear_pista(id)?;
    e.deshacer()?;
    let nuevo = e.crear_pista(id)?;
    assert_ne!(anterior, nuevo);
    assert!(e.documento().capas(anterior).is_err());
    for _ in 2..MAX_PISTAS {
        e.crear_pista(id)?;
    }
    assert!(e.crear_pista(id).is_err());
    assert_eq!(e.documento().pistas(), MAX_PISTAS);
    e.cambiar_marca(
        nuevo,
        Marca {
            pista: 1,
            oculta: true,
            ..Marca::default()
        },
    )?;
    assert_eq!(e.trazar(nuevo, [(0, 0, [1; 4])]), Err(Error::CapaInvalida));
    Ok(())
}

#[test]
fn mover_entre_pistas_intercaladas_conserva_los_tiempos() -> Result<(), Error> {
    let doc = Documento::crear(Dimensiones::crear(2, 2)?);
    let a = doc.primero();
    let mut editor = Editor::crear(doc, SinCompresion, 1 << 20);
    let b = editor.crear_fotograma(a)?;
    let otra = editor.crear_pista(b)?;
    let c = editor.crear_fotograma(b)?;
    editor.cambiar_marca(
        a,
        Marca {
            espacio: 1,
            oculta: true,
            ..Marca::default()
        },
    )?;
    editor.cambiar_marca(
        b,
        Marca {
            unir: true,
            ..Marca::default()
        },
    )?;
    let antes = editor.documento().capturar(24)?;
    assert!(editor.mover_fotograma(c, 1).is_err());
    assert!(editor.mover_fotograma(c, 0)?);
    let d = editor.documento();
    assert_eq!(d.en_tiempo(0, 0), Some(c));
    assert_eq!(d.en_tiempo(0, 2), Some(a));
    assert_eq!(d.en_tiempo(0, 3), Some(b));
    assert_eq!(d.en_tiempo(1, 0), Some(otra));
    assert_eq!(d.grupo(c)?, 0..3);
    assert!(!d.visible(0));
    assert_eq!(d.capturar(24)?.marcas(), antes.marcas());
    assert!(editor.deshacer()?);
    assert!(editor.documento().coincide(&antes, 24));
    assert_eq!(editor.documento().en_tiempo(0, 0), Some(a));
    assert!(editor.rehacer()?);
    assert_eq!(editor.documento().en_tiempo(0, 0), Some(c));
    Ok(())
}

#[test]
fn comparar_ventanas_con_busqueda_individual() -> Result<(), Error> {
    let doc = Documento::crear(Dimensiones::crear(1, 1)?);
    let a = doc.primero();
    let mut editor = Editor::crear(doc, SinCompresion, 1 << 20);
    let b = editor.crear_pista(a)?;
    for i in 0..48 {
        let id = editor.crear_fotograma(if i % 2 == 0 { a } else { b })?;
        let mut marca = editor.documento().marcas()[id.indice()];
        marca.espacio = i % 5;
        editor.cambiar_marca(id, marca)?;
    }
    let d = editor.documento();
    for pista in 0..=2 {
        for inicio in 0..100 {
            let rango = inicio..inicio + 20;
            assert!(
                d.recorrer_pista(pista, rango.clone())
                    .eq(rango.map(|t| d.en_tiempo(pista, t)))
            );
        }
    }
    Ok(())
}

#[test]
fn eliminar_lote_restaura_pixeles_grupos_y_pistas() -> Result<(), Error> {
    let doc = Documento::crear(Dimensiones::crear(2, 2)?);
    let a = doc.primero();
    let mut editor = Editor::crear(doc, SinCompresion, 1 << 20);
    let b = editor.crear_fotograma(a)?;
    let otra = editor.crear_pista(b)?;
    let c = editor.crear_fotograma(b)?;
    editor.trazar(b, [(0, 0, [12, 34, 56, 255])])?;
    editor.cambiar_capa(
        b,
        trazo_core::AccionCapa::CambiarExposicion(Some(trazo_core::Exposicion::crear(1, 2)?)),
    )?;
    editor.cambiar_marca(
        a,
        Marca {
            oculta: true,
            ..Marca::default()
        },
    )?;
    editor.cambiar_marca(
        b,
        Marca {
            unir: true,
            ..Marca::default()
        },
    )?;
    let anterior = editor.documento().capturar(24)?;
    let actual = editor.eliminar_fotogramas(&[a, c], c)?;
    assert_eq!(editor.documento().contar_fotogramas(), 2);
    assert_eq!(editor.documento().posicion(actual)?, 0);
    assert!(!editor.documento().visible(0));
    assert!(editor.documento().visible(1));
    assert!(editor.documento().capas(a).is_err());
    assert!(editor.documento().capas(c).is_err());
    assert_eq!(
        editor.documento().capas(actual)?.activa().exposicion,
        Some(trazo_core::Exposicion::crear(0, 0)?)
    );
    assert_eq!(
        editor.documento().obtener_capa(actual)?.leer_pixel(0, 0)?,
        [12, 34, 56, 255]
    );
    assert!(editor.deshacer()?);
    assert!(editor.documento().coincide(&anterior, 24));
    assert!(editor.documento().capas(otra).is_ok());
    assert!(editor.rehacer()?);
    let vacio = editor.eliminar_fotogramas(&[actual], actual)?;
    assert_ne!(actual, vacio);
    assert_eq!(editor.documento().contar_fotogramas(), 2);
    assert_eq!(
        editor.documento().obtener_capa(vacio)?.leer_pixel(0, 0)?,
        [0; 4]
    );
    assert!(editor.deshacer()?);
    assert!(editor.deshacer()?);
    assert!(editor.documento().coincide(&anterior, 24));
    Ok(())
}

#[test]
fn rechazar_borrado_sin_presupuesto_sin_perder_el_dibujo() -> Result<(), Error> {
    let mut doc = Documento::crear(Dimensiones::crear(2, 2)?);
    let id = doc.primero();
    doc.editar_capa(id)?.escribir_pixel(0, 0, [1, 2, 3, 255])?;
    let mut editor = Editor::crear(doc, SinCompresion, 512);
    let antes = editor.documento().capturar(24)?;
    assert_eq!(
        editor.eliminar_fotogramas(&[id], id),
        Err(Error::PresupuestoInsuficiente)
    );
    assert!(editor.documento().coincide(&antes, 24));
    assert!(!editor.deshacer()?);
    Ok(())
}
