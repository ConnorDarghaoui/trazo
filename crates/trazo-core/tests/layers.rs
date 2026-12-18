#![forbid(unsafe_code)]
//! @file layers.rs
//! @brief Pruebas de operaciones e historial de capas.

use trazo_core::{
    AccionCapa, Dimensiones, Documento, Editor, Error, Exposicion, IdCarpeta, MAX_CAPAS,
    ModoMezcla, SinCompresion,
};

#[test]
fn aislar_copias_y_deshacer_en_la_capa_original() -> Result<(), Error> {
    let mut editor = Editor::crear(
        Documento::crear(Dimensiones::crear(129, 2)?),
        SinCompresion,
        1024 * 1024,
    );
    let id = editor.documento().primero();
    let base = editor.documento().capas(id)?.activa().id;
    editor.trazar(id, [(128, 1, [3; 4])])?;
    editor.cambiar_capa(id, AccionCapa::Duplicar)?;
    let copia = editor.documento().capas(id)?.activa().id;
    editor.trazar(id, [(128, 1, [8; 4])])?;
    editor.seleccionar_capa(id, base)?;
    assert_eq!(
        editor.documento().obtener_capa(id)?.leer_pixel(128, 1)?,
        [3; 4]
    );
    assert!(editor.deshacer()?);
    assert_eq!(editor.documento().capas(id)?.activa().id, copia);
    assert_eq!(
        editor.documento().obtener_capa(id)?.leer_pixel(128, 1)?,
        [3; 4]
    );
    editor.seleccionar_capa(id, base)?;
    assert!(editor.rehacer()?);
    assert_eq!(
        editor.documento().obtener_capa(id)?.leer_pixel(128, 1)?,
        [8; 4]
    );
    let inicial = editor.documento().capas(id)?.clone();
    for accion in [
        AccionCapa::Bajar,
        AccionCapa::CambiarOpacidad(73),
        AccionCapa::AlternarVisibilidad,
    ] {
        assert!(editor.cambiar_capa(id, accion)?);
    }
    assert_eq!(
        editor.trazar(id, [(0, 0, [1; 4])]),
        Err(Error::CapaInvalida)
    );
    let antes = editor.documento().capas(id)?.clone();
    editor.cambiar_capa(id, AccionCapa::Eliminar)?;
    assert_eq!(editor.seleccionar_capa(id, copia), Err(Error::CapaInvalida));
    assert!(editor.deshacer()?);
    assert!(editor.documento().capas(id)? == &antes);
    for _ in 0..3 {
        assert!(editor.deshacer()?);
    }
    assert!(editor.documento().capas(id)? == &inicial);
    for _ in 0..4 {
        assert!(editor.rehacer()?);
    }
    assert_eq!(editor.documento().capas(id)?.activa().id, base);
    Ok(())
}

#[test]
fn proteger_limites_y_evitar_identidades_reutilizadas() -> Result<(), Error> {
    let mut editor = Editor::crear(
        Documento::crear(Dimensiones::crear(1, 1)?),
        SinCompresion,
        65536,
    );
    let id = editor.documento().primero();
    assert_eq!(
        editor.cambiar_capa(id, AccionCapa::Eliminar),
        Err(Error::CapaInvalida)
    );
    editor.cambiar_capa(id, AccionCapa::Crear)?;
    let descartada = editor.documento().capas(id)?.activa().id;
    editor.deshacer()?;
    for _ in 1..MAX_CAPAS {
        editor.cambiar_capa(id, AccionCapa::Crear)?;
    }
    assert!(!editor.rehacer()?);
    assert_eq!(
        editor.seleccionar_capa(id, descartada),
        Err(Error::CapaInvalida)
    );
    assert_eq!(
        editor.cambiar_capa(id, AccionCapa::Duplicar),
        Err(Error::CapaInvalida)
    );
    let copia = editor.duplicar_fotograma(id)?;
    assert!(editor.documento().capas(id)? == editor.documento().capas(copia)?);
    editor.cambiar_capa(copia, AccionCapa::Eliminar)?;
    assert_eq!(editor.documento().capas(id)?.lista().len(), MAX_CAPAS);
    Ok(())
}

#[test]
fn rehacer_duplicacion_con_la_seleccion_original() -> Result<(), Error> {
    let mut editor = Editor::crear(
        Documento::crear(Dimensiones::crear(2, 2)?),
        SinCompresion,
        65536,
    );
    let id = editor.documento().primero();
    let base = editor.documento().capas(id)?.activa().id;
    editor.cambiar_capa(id, AccionCapa::Crear)?;
    let copia = editor.duplicar_fotograma(id)?;
    let original = editor.documento().capas(copia)?.clone();
    editor.deshacer()?;
    editor.seleccionar_capa(id, base)?;
    editor.rehacer()?;
    assert!(editor.documento().capas(copia)? == &original);
    Ok(())
}

#[test]
fn aplicar_y_deshacer_propiedades_avanzadas_y_carpetas() -> Result<(), Error> {
    assert_eq!(Exposicion::crear(5, 2), Err(Error::DatosInvalidos));
    let exp = Exposicion::crear(2, 6)?;
    assert!(!exp.contiene(1) && exp.contiene(2) && exp.contiene(6) && !exp.contiene(7));

    let mut editor = Editor::crear(
        Documento::crear(Dimensiones::crear(4, 4)?),
        SinCompresion,
        65536,
    );
    let id = editor.documento().primero();
    let base = editor.documento().capas(id)?.activa().id;
    assert!(editor.documento().capas(id)?.activa().es_basica());

    editor.cambiar_capa(id, AccionCapa::Crear)?;
    let superior = editor.documento().capas(id)?.activa().id;

    assert!(!editor.cambiar_capa(id, AccionCapa::CambiarModo(ModoMezcla::Normal))?);
    assert!(editor.cambiar_capa(id, AccionCapa::CambiarModo(ModoMezcla::Multiplicar))?);
    assert!(editor.cambiar_capa(id, AccionCapa::AlternarRecorte)?);
    assert_eq!(
        editor.cambiar_capa(id, AccionCapa::AsignarCarpeta(Some(IdCarpeta(0)))),
        Err(Error::CapaInvalida)
    );
    assert!(editor.cambiar_capa(id, AccionCapa::AsignarCarpeta(Some(IdCarpeta(1))))?);
    assert!(editor.cambiar_capa(id, AccionCapa::CambiarExposicion(Some(exp)))?);

    let activa = editor.documento().capas(id)?.activa();
    assert_eq!(activa.modo, ModoMezcla::Multiplicar);
    assert!(activa.recortar);
    assert_eq!(activa.carpeta, Some(IdCarpeta(1)));
    assert_eq!(activa.exposicion, Some(exp));
    assert!(!activa.es_basica());
    assert!(activa.activa_en_fotograma(4));
    assert!(!activa.activa_en_fotograma(0));

    // Agrupar la capa base en la misma carpeta con distinta visibilidad y alternar carpeta.
    editor.seleccionar_capa(id, base)?;
    editor.cambiar_capa(id, AccionCapa::AsignarCarpeta(Some(IdCarpeta(1))))?;
    editor.cambiar_capa(id, AccionCapa::AlternarVisibilidad)?;
    assert!(!editor.documento().capas(id)?.lista()[0].visible);
    assert!(editor.documento().capas(id)?.lista()[1].visible);

    // Como hay una capa visible en la carpeta, alternar oculta todas.
    editor.cambiar_capa(id, AccionCapa::AlternarVisibilidadCarpeta(IdCarpeta(1)))?;
    assert!(
        editor
            .documento()
            .capas(id)?
            .lista()
            .iter()
            .all(|c| !c.visible)
    );

    // Deshacer restaura la visibilidad heterogénea previa (base oculta, superior visible).
    editor.deshacer()?;
    assert!(!editor.documento().capas(id)?.lista()[0].visible);
    assert!(editor.documento().capas(id)?.lista()[1].visible);

    // Rehacer vuelve a ocultar todas, y una segunda alternancia las muestra todas.
    editor.rehacer()?;
    editor.cambiar_capa(id, AccionCapa::AlternarVisibilidadCarpeta(IdCarpeta(1)))?;
    assert!(
        editor
            .documento()
            .capas(id)?
            .lista()
            .iter()
            .all(|c| c.visible)
    );

    // Deshacer hasta el cambio de modo en `superior` restaura los valores.
    editor.seleccionar_capa(id, superior)?;
    for _ in 0..8 {
        assert!(editor.deshacer()?);
    }
    assert!(editor.documento().capas(id)?.activa().es_basica());
    Ok(())
}

#[test]
fn importar_capa_se_deshace_y_rehace_con_el_mismo_id() -> Result<(), Error> {
    let d = Dimensiones::crear(2, 2)?;
    let mut editor = Editor::crear(Documento::crear(d), SinCompresion, 1 << 20);
    let id = editor.documento().primero();
    let original = editor.documento().capas(id)?.activa().id;
    let mut capa = trazo_core::Capa::crear(d);
    capa.escribir_pixel(1, 1, [25, 50, 75, 100])?;
    editor.cambiar_capa(id, AccionCapa::Importar(capa.clone()))?;
    let importada = editor.documento().capas(id)?.activa().id;
    assert_ne!(original, importada);
    assert!(editor.deshacer()?);
    assert_eq!(editor.documento().capas(id)?.lista().len(), 1);
    assert_eq!(editor.documento().capas(id)?.activa().id, original);
    assert!(editor.rehacer()?);
    assert_eq!(editor.documento().capas(id)?.activa().id, importada);
    assert!(editor.documento().obtener_capa(id)? == &capa);
    Ok(())
}
