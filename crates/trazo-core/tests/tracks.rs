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
