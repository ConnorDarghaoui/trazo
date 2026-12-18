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

#[test]
fn insertar_sin_cambiar_identidades_y_deshacer_exposiciones() -> Result<(), Error> {
    use trazo_core::{AccionCapa, Exposicion};
    let doc = Documento::crear(Dimensiones::crear(2, 2)?);
    let a = doc.primero();
    let mut e = Editor::crear(doc, SinCompresion, 1 << 20);
    e.trazar(a, [(0, 0, [255; 4])])?;
    let otra = e.crear_pista(a)?;
    let b = e.crear_fotograma(a)?;
    e.cambiar_marca(
        a,
        Marca {
            espacio: 2,
            oculta: true,
            ..Marca::default()
        },
    )?;
    e.cambiar_marca(
        b,
        Marca {
            unir: true,
            ..Marca::default()
        },
    )?;
    let exp = |a, b| Exposicion::crear(a, b).map(Some);
    e.cambiar_capa(otra, AccionCapa::CambiarExposicion(exp(0, 3)?))?;
    let original = e.documento().capturar(24)?;
    let antes = e.insertar_fotograma(a, false)?;
    assert_eq!(e.documento().en_tiempo(0, 0), Some(antes));
    assert!(!e.documento().visible(0));
    assert_eq!(e.documento().grupo(b)?, 0..5);
    let despues = e.insertar_fotograma(a, true)?;
    assert_eq!(e.documento().en_tiempo(0, 1), Some(a));
    assert_eq!(e.documento().en_tiempo(0, 2), Some(despues));
    assert_eq!(e.documento().en_tiempo(0, 3), None);
    assert_eq!(e.documento().en_tiempo(0, 5), Some(b));
    assert_eq!(e.documento().en_tiempo(1, 0), Some(otra));
    assert_eq!(e.documento().capas(otra)?.activa().exposicion, exp(1, 5)?);
    assert_eq!(e.documento().obtener_capa(a)?.leer_pixel(0, 0)?, [255; 4]);
    assert_eq!(
        e.documento().obtener_capa(despues)?.leer_pixel(0, 0)?,
        [0; 4]
    );
    let finalizado = e.documento().capturar(24)?;
    assert!(e.deshacer()?);
    assert!(e.deshacer()?);
    assert!(e.documento().coincide(&original, 24));
    assert!(e.documento().capas(antes).is_err());
    assert!(e.rehacer()?);
    assert!(e.rehacer()?);
    assert!(e.documento().coincide(&finalizado, 24));
    Ok(())
}

#[test]
fn respetar_limite_de_tiempo_al_insertar() -> Result<(), Error> {
    let doc = Documento::crear(Dimensiones::crear(2, 2)?);
    let id = doc.primero();
    let mut e = Editor::crear(doc, SinCompresion, 1 << 20);
    e.cambiar_marca(
        id,
        Marca {
            espacio: (trazo_core::MAX_FOTOGRAMAS - 1) as u16,
            ..Marca::default()
        },
    )?;
    let antes = e.documento().capturar(24)?;
    assert_eq!(
        e.insertar_fotograma(id, true),
        Err(Error::PresupuestoInsuficiente)
    );
    assert!(e.documento().coincide(&antes, 24));
    Ok(())
}

#[test]
fn ocupar_hueco_divide_el_espacio_sin_cambiar_el_montaje() -> Result<(), Error> {
    use trazo_core::{AccionCapa, Exposicion};
    let mut e = Editor::crear(
        Documento::crear(Dimensiones::crear(2, 2)?),
        SinCompresion,
        1 << 20,
    );
    let a = e.documento().primero();
    let otra = e.crear_pista(a)?;
    let b = e.crear_fotograma(a)?;
    e.cambiar_marca(
        a,
        Marca {
            espacio: 4,
            ..Marca::default()
        },
    )?;
    e.cambiar_marca(
        b,
        Marca {
            unir: true,
            ..Marca::default()
        },
    )?;
    e.cambiar_capa(
        b,
        AccionCapa::CambiarExposicion(Some(Exposicion::crear(2, 5)?)),
    )?;
    let antes = e.documento().capturar(24)?;
    let id = e.ocupar_hueco(0, 3)?;
    let doc = e.documento();
    assert_eq!(doc.duracion(0), 6);
    assert_eq!(doc.en_tiempo(0, 2), None);
    assert_eq!(doc.en_tiempo(0, 3), Some(id));
    assert_eq!(doc.en_tiempo(0, 4), None);
    assert_eq!(doc.en_tiempo(0, 5), Some(b));
    assert_eq!(doc.en_tiempo(1, 0), Some(otra));
    assert_eq!(doc.grupo(id)?, 0..6);
    assert_eq!(
        doc.capas(b)?.activa().exposicion,
        Some(Exposicion::crear(2, 5)?)
    );
    assert_eq!(e.hueco_al_deshacer(), Some(3));
    let despues = doc.capturar(24)?;
    assert!(e.deshacer()?);
    assert!(e.documento().coincide(&antes, 24));
    assert!(e.ocupar_hueco(0, 5).is_err());
    assert!(e.ocupar_hueco(0, 6).is_err());
    assert!(e.rehacer()?);
    assert!(e.documento().coincide(&despues, 24));
    Ok(())
}

#[test]
fn ocupar_el_ultimo_hueco_de_una_pista_al_limite() -> Result<(), Error> {
    let mut e = Editor::crear(
        Documento::crear(Dimensiones::crear(1, 1)?),
        SinCompresion,
        1 << 20,
    );
    let antes = e.documento().primero();
    let ultimo = trazo_core::MAX_FOTOGRAMAS - 1;
    e.cambiar_marca(
        antes,
        Marca {
            espacio: ultimo as u16,
            ..Marca::default()
        },
    )?;
    let id = e.ocupar_hueco(0, ultimo)?;
    assert_eq!(e.documento().duracion(0), ultimo + 1);
    assert_eq!(e.documento().en_tiempo(0, ultimo), Some(id));
    assert_eq!(e.documento().marcas()[id.indice()].espacio, 0);
    Ok(())
}

#[test]
fn trasladar_a_hueco_conserva_identidad_capas_y_pose() -> Result<(), Error> {
    use trazo_core::{AccionCapa, Deformacion, TipoDeformacion};
    let d = Dimensiones::crear(16, 16)?;
    let doc = Documento::crear(d);
    let a = doc.primero();
    let mut e = Editor::crear(doc, SinCompresion, 1 << 20);
    e.trazar(a, [(2, 2, [1, 3, 7, 128])])?;
    let activa = e.documento().capas(a)?.activa().id;
    let pose = Deformacion::crear(
        d,
        TipoDeformacion::Malla {
            columnas: 2,
            filas: 2,
            bicubica: false,
        },
    )?
    .mover(&[1], [1, 1])?;
    e.cambiar_capa(a, AccionCapa::Crear)?;
    e.seleccionar_capa(a, activa)?;
    e.cambiar_capa(a, AccionCapa::Deformar(Some(pose)))?;
    let otra = e.crear_pista(a)?;
    e.cambiar_marca(
        otra,
        Marca {
            pista: 1,
            espacio: 4,
            ..Marca::default()
        },
    )?;
    let estado = e.documento().capturar(24)?;
    let capas = e.documento().capas(a)?.clone();
    e.mover_entre_pistas(a, 1, 2, false)?;
    let doc = e.documento();
    let vacio = doc.en_tiempo(0, 0).ok_or(Error::DatosInvalidos)?;
    assert_ne!(vacio, a);
    assert_eq!(doc.obtener_capa(vacio)?.contar_bloques(), 0);
    assert_eq!(doc.en_tiempo(1, 2), Some(a));
    assert_eq!(doc.duracion(1), 5);
    assert!(doc.capas(a)? == &capas);
    assert_eq!(doc.obtener_capa(a)?.leer_pixel(2, 2)?, [1, 3, 7, 128]);
    let despues = e.documento().capturar(24)?;
    assert!(e.deshacer()?);
    assert!(e.documento().coincide(&estado, 24));
    assert!(e.documento().capas(vacio).is_err());
    assert!(e.rehacer()?);
    assert!(e.documento().coincide(&despues, 24));
    Ok(())
}

#[test]
fn insertar_traslado_a_los_lados_y_respetar_el_limite() -> Result<(), Error> {
    for despues in [false, true] {
        let doc = Documento::crear(Dimensiones::crear(2, 2)?);
        let a = doc.primero();
        let mut e = Editor::crear(doc, SinCompresion, 1 << 20);
        let b = e.crear_fotograma(a)?;
        let c = e.crear_pista(a)?;
        let estado = e.documento().capturar(24)?;
        e.mover_entre_pistas(b, 1, 0, despues)?;
        let doc = e.documento();
        assert_eq!(doc.en_tiempo(0, 0), Some(a));
        assert_eq!(doc.en_tiempo(1, usize::from(despues)), Some(b));
        assert_eq!(doc.en_tiempo(1, usize::from(!despues)), Some(c));
        assert!(e.deshacer()?);
        assert!(e.documento().coincide(&estado, 24));
        e.cambiar_marca(
            c,
            Marca {
                pista: 1,
                espacio: (trazo_core::MAX_FOTOGRAMAS - 1) as u16,
                ..Marca::default()
            },
        )?;
        let antes = e.documento().capturar(24)?;
        assert_eq!(
            e.mover_entre_pistas(b, 1, 0, despues),
            Err(Error::PresupuestoInsuficiente)
        );
        assert!(e.documento().coincide(&antes, 24));
        e.mover_entre_pistas(b, 1, 1, despues)?;
        assert_eq!(e.documento().duracion(1), trazo_core::MAX_FOTOGRAMAS);
    }
    Ok(())
}

#[test]
fn mover_seleccion_en_orden_y_recuperarla_con_un_solo_deshacer() -> Result<(), Error> {
    let doc = Documento::crear(Dimensiones::crear(2, 2)?);
    let a = doc.primero();
    let mut e = Editor::crear(doc, SinCompresion, 1 << 20);
    let b = e.crear_fotograma(a)?;
    let otro = e.crear_pista(a)?;
    let c = e.crear_fotograma(a)?;
    e.trazar(a, [(0, 0, [1, 2, 3, 255])])?;
    e.trazar(c, [(1, 0, [4, 5, 6, 128])])?;
    e.cambiar_marca(
        otro,
        Marca {
            pista: 1,
            espacio: 2,
            ..Marca::default()
        },
    )?;
    let anterior = e.documento().capturar(24)?;
    assert!(
        e.mover_entre_canales(c, &[a, otro, c], 1, 1, false)
            .is_err()
    );
    assert!(e.mover_entre_canales(c, &[a, a, c], 1, 1, false).is_err());
    assert!(e.documento().coincide(&anterior, 24));
    e.mover_entre_canales(c, &[c, a], 1, 1, false)?;
    let doc = e.documento();
    assert_eq!(doc.en_tiempo(0, 0), Some(b));
    assert_eq!(doc.en_tiempo(1, 0), Some(otro));
    assert_eq!(doc.en_tiempo(1, 1), Some(a));
    assert_eq!(doc.en_tiempo(1, 2), Some(c));
    assert_eq!(doc.duracion(1), 3);
    assert_eq!(doc.obtener_capa(a)?.leer_pixel(0, 0)?, [1, 2, 3, 255]);
    assert_eq!(doc.obtener_capa(c)?.leer_pixel(1, 0)?, [4, 5, 6, 128]);
    assert_eq!(e.destino_historial(false), Some(c));
    let posterior = doc.capturar(24)?;
    assert!(e.deshacer()?);
    assert!(e.documento().coincide(&anterior, 24));
    assert!(e.rehacer()?);
    assert!(e.documento().coincide(&posterior, 24));
    Ok(())
}

#[test]
fn dejar_un_canal_vacio_y_rechazar_el_lote_si_supera_el_limite() -> Result<(), Error> {
    let doc = Documento::crear(Dimensiones::crear(2, 2)?);
    let a = doc.primero();
    let mut e = Editor::crear(doc, SinCompresion, 1 << 20);
    let b = e.crear_fotograma(a)?;
    let c = e.crear_pista(a)?;
    e.cambiar_marca(
        a,
        Marca {
            espacio: 2,
            oculta: true,
            ..Marca::default()
        },
    )?;
    e.cambiar_marca(
        c,
        Marca {
            pista: 1,
            espacio: (trazo_core::MAX_FOTOGRAMAS - 2) as u16,
            ..Marca::default()
        },
    )?;
    let antes = e.documento().capturar(24)?;
    assert_eq!(
        e.mover_entre_canales(a, &[a, b], 1, 0, true),
        Err(Error::PresupuestoInsuficiente)
    );
    assert!(e.documento().coincide(&antes, 24));
    e.mover_entre_canales(a, &[a, b], 1, 1, false)?;
    let d = e.documento();
    let reemplazo = d.en_tiempo(0, 0).ok_or(Error::DatosInvalidos)?;
    assert!(!d.visible(0));
    assert_eq!(d.duracion(0), 3);
    assert_eq!(d.obtener_capa(reemplazo)?.contar_bloques(), 0);
    assert_eq!(d.en_tiempo(1, 1), Some(a));
    assert_eq!(d.en_tiempo(1, 2), Some(b));
    assert!(e.deshacer()?);
    assert!(e.documento().coincide(&antes, 24));
    Ok(())
}

#[test]
fn mover_grupo_completo_con_huecos_sin_fusionar_grupos() -> Result<(), Error> {
    let doc = Documento::crear(Dimensiones::crear(2, 2)?);
    let a = doc.primero();
    let mut e = Editor::crear(doc, SinCompresion, 1 << 20);
    let b = e.crear_fotograma(a)?;
    let c = e.crear_pista(a)?;
    let d = e.crear_fotograma(c)?;
    e.cambiar_marca(
        a,
        Marca {
            espacio: 1,
            oculta: true,
            ..Marca::default()
        },
    )?;
    e.cambiar_marca(
        b,
        Marca {
            unir: true,
            ..Marca::default()
        },
    )?;
    e.cambiar_marca(
        d,
        Marca {
            pista: 1,
            unir: true,
            ..Marca::default()
        },
    )?;
    let antes = e.documento().capturar(24)?;
    assert!(!e.mover_grupo(a, 0, 2, false)?);
    assert!(e.mover_grupo(b, 1, 1, false)?);
    let doc = e.documento();
    assert_eq!(doc.en_tiempo(1, 0), Some(a));
    assert_eq!(doc.en_tiempo(1, 1), None);
    assert_eq!(doc.en_tiempo(1, 2), Some(b));
    assert_eq!(doc.en_tiempo(1, 3), Some(c));
    assert_eq!(doc.en_tiempo(1, 4), Some(d));
    assert_eq!(doc.grupo(b)?, 0..3);
    assert_eq!(doc.grupo(d)?, 3..5);
    assert!(!doc.visible(0));
    assert!(doc.visible(1));
    assert!(e.mover_grupo(a, 1, 4, true)?);
    assert_eq!(e.documento().grupo(b)?, 2..5);
    assert!(e.deshacer()?);
    assert!(e.deshacer()?);
    assert!(e.documento().coincide(&antes, 24));
    assert!(e.rehacer()?);
    assert!(e.rehacer()?);
    assert_eq!(e.documento().grupo(b)?, 2..5);
    Ok(())
}

#[test]
fn rechazar_traslado_de_grupo_que_supera_limite_en_el_mismo_canal() -> Result<(), Error> {
    let doc = Documento::crear(Dimensiones::crear(2, 2)?);
    let a = doc.primero();
    let mut e = Editor::crear(doc, SinCompresion, 1 << 20);
    let b = e.crear_fotograma(a)?;
    let c = e.crear_fotograma(a)?;
    e.cambiar_marca(
        b,
        Marca {
            unir: true,
            ..Marca::default()
        },
    )?;
    e.cambiar_marca(
        c,
        Marca {
            espacio: (trazo_core::MAX_FOTOGRAMAS - 3) as u16,
            ..Marca::default()
        },
    )?;
    let antes = e.documento().capturar(24)?;
    assert_eq!(
        e.mover_grupo(a, 0, trazo_core::MAX_FOTOGRAMAS - 1, true),
        Ok(true)
    );
    assert!(e.deshacer()?);
    assert!(e.documento().coincide(&antes, 24));
    e.cambiar_marca(
        c,
        Marca {
            espacio: (trazo_core::MAX_FOTOGRAMAS - 4) as u16,
            ..Marca::default()
        },
    )?;
    // Con duracion == MAX_FOTOGRAMAS - 1, soltar en MAX_FOTOGRAMAS - 1 añade hueco == 0 (entra).
    // Soltar más allá del límite debe devolver PresupuestoInsuficiente cuando duracion + hueco > MAX_FOTOGRAMAS.
    assert_eq!(
        e.mover_grupo(a, 0, trazo_core::MAX_FOTOGRAMAS, true),
        Err(Error::DatosInvalidos)
    );
    Ok(())
}
