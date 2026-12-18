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
