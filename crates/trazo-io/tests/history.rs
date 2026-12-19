#![forbid(unsafe_code)]
//! @file history.rs
//! @brief Pruebas de historial del editor con compresión LZ4.

use trazo_core::{BYTES_BLOQUE, Compresor, Dimensiones, Documento, Editor, Error};
use trazo_io::Lz4;

const TINTA: [u8; 4] = [7, 65, 8, 128];

#[test]
fn restaurar_lote_y_conservar_rama_ante_error() -> Result<(), Error> {
    let mut editor = Editor::crear(Documento::crear(Dimensiones::crear(259, 129)?), Lz4, 4096);
    let id = editor.documento().primero();
    let puntos = [(127, 127, TINTA), (128, 128, TINTA), (258, 0, TINTA)];
    assert!(!editor.deshacer()?);
    assert!(editor.trazar(id, puntos)?);
    assert!(editor.memoria_bytes() < BYTES_BLOQUE);
    assert!(editor.deshacer()?);
    assert_eq!(editor.documento().obtener_capa(id)?.contar_bloques(), 0);
    assert_eq!(
        editor.trazar(id, [(0, 0, TINTA), (259, 0, TINTA)]),
        Err(Error::FueraDelLienzo)
    );
    assert!(!editor.trazar(id, [(1, 0, TINTA), (1, 0, [1, 2, 3, 0])])?);
    assert!(editor.rehacer()?);
    for (x, y, color) in puntos {
        assert_eq!(
            editor.documento().obtener_capa(id)?.leer_pixel(x, y)?,
            color
        );
    }
    assert!(editor.trazar(id, [(258, 0, [0; 4])])?);
    assert_eq!(editor.documento().obtener_capa(id)?.contar_bloques(), 2);
    assert!(editor.deshacer()?);
    assert_eq!(
        editor.documento().obtener_capa(id)?.leer_pixel(258, 0)?,
        TINTA
    );
    assert!(editor.trazar(id, [(1, 1, TINTA)])?);
    assert!(!editor.rehacer()?);
    Ok(())
}

#[test]
fn aislar_documentos_y_no_reciclar_identidades() -> Result<(), Error> {
    let dimensiones = Dimensiones::crear(1, 1)?;
    let mut a = Editor::crear(Documento::crear(dimensiones), Lz4, 4096);
    let mut b = Editor::crear(Documento::crear(dimensiones), Lz4, 4096);
    let id = a.documento().primero();
    let copia = a.duplicar_fotograma(id)?;
    a.trazar(copia, [(0, 0, TINTA)])?;
    assert!(a.deshacer()? && a.deshacer()?);
    assert!(!b.deshacer()?);
    assert!(a.rehacer()? && a.rehacer()?);
    assert_eq!(a.documento().obtener_capa(copia)?.leer_pixel(0, 0)?, TINTA);
    assert_eq!(a.documento().obtener_capa(id)?.leer_pixel(0, 0)?, [0; 4]);
    assert!(a.deshacer()? && a.deshacer()?);
    assert_ne!(a.duplicar_fotograma(id)?, copia);
    assert!(matches!(
        a.documento().obtener_capa(copia),
        Err(Error::FotogramaInexistente)
    ));
    assert!(!a.rehacer()?);
    Ok(())
}

#[test]
fn acotar_historial_sin_perder_el_estado_actual() -> Result<(), Error> {
    let mut editor = Editor::crear(Documento::crear(Dimensiones::crear(256, 128)?), Lz4, 512);
    let id = editor.documento().primero();
    for x in 0..1000 {
        assert!(editor.trazar(id, [(x % 128, x / 128, TINTA)])?);
        assert!(editor.memoria_bytes() <= 512);
    }
    assert!(editor.deshacer()?);
    assert!(!editor.deshacer()?);
    assert_eq!(
        editor.trazar(id, [(0, 0, [0; 4]), (128, 0, TINTA)]),
        Err(Error::PresupuestoInsuficiente)
    );
    assert_eq!(
        editor.documento().obtener_capa(id)?.leer_pixel(0, 0)?,
        TINTA
    );
    assert!(editor.rehacer()?);
    Ok(())
}

#[test]
fn conservar_bloque_sin_ahorro_y_rechazar_datos_invalidos() -> Result<(), Error> {
    let datos: Vec<u8> = (0..=255u8).cycle().take(BYTES_BLOQUE).collect();
    assert!(Lz4.comprimir(&datos)?.is_none());
    let mut destino = vec![0; BYTES_BLOQUE];
    for entrada in [&[][..], &[0, 0, 0], &[0, 1, 0], &[255, 255], &[16, 1]] {
        assert!(Lz4.descomprimir(entrada, &mut destino).is_err());
    }
    let mut editor = Editor::crear(
        Documento::crear(Dimensiones::crear(128, 128)?),
        Lz4,
        2 * BYTES_BLOQUE,
    );
    let id = editor.documento().primero();
    editor.trazar(
        id,
        (0..16384u32).map(|i| (i % 128, i / 128, [i.to_le_bytes()[0], 1, 2, 255])),
    )?;
    assert!(editor.memoria_bytes() >= BYTES_BLOQUE);
    assert!(editor.deshacer()? && editor.rehacer()?);
    for i in 0..16384u32 {
        assert_eq!(
            editor
                .documento()
                .obtener_capa(id)?
                .leer_pixel(i % 128, i / 128)?,
            [i.to_le_bytes()[0], 1, 2, 255]
        );
    }
    Ok(())
}

#[test]
fn conservar_literales_en_limites_de_racha() -> Result<(), Error> {
    let mut original = vec![0; BYTES_BLOQUE];
    let mut i = 0;
    for largo in 1..=64 {
        original[i..i + largo].fill(largo as u8);
        i += largo;
    }
    original[BYTES_BLOQUE - 5..].copy_from_slice(&[9, 8, 7, 6, 5]);
    let datos = Lz4.comprimir(&original)?.ok_or(Error::DatosInvalidos)?;
    let mut copia = vec![0; BYTES_BLOQUE];
    Lz4.descomprimir(&datos, &mut copia)?;
    assert_eq!(copia, original);
    Ok(())
}
