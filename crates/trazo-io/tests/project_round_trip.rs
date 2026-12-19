#![forbid(unsafe_code)]
//! @file project_round_trip.rs
//! @brief Pruebas de ida y vuelta, respaldo e integridad de proyectos.

use std::fs;

use tempfile::tempdir;
use trazo_core::{Capa, Dimensiones};
use trazo_io::{abrir_proyecto, guardar_proyecto, recuperar_proyecto};

type Resultado = Result<(), Box<dyn std::error::Error>>;

#[test]
fn preservar_bordes_alfa_y_version_anterior() -> Resultado {
    let dir = tempdir()?;
    let ruta = dir.path().join("dibujo.trazo");
    let dimensiones = Dimensiones::crear(512, 320)?;
    let mut capa = Capa::crear(dimensiones);
    guardar_proyecto(&ruta, &capa, None, || false)?;
    assert!(abrir_proyecto(&ruta, dimensiones)? == capa);
    let vacia = capa.clone();
    for (x, y) in [(0, 0), (127, 127), (128, 128), (511, 319)] {
        capa.escribir_pixel(x, y, [17, 23, 90, 1])?;
    }
    guardar_proyecto(&ruta, &capa, Some(&vacia), || false)?;
    assert!(abrir_proyecto(&ruta, dimensiones)? == capa);
    assert!(recuperar_proyecto(&ruta, dimensiones)? == vacia);
    guardar_proyecto(&ruta, &vacia, Some(&capa), || false)?;
    assert!(recuperar_proyecto(&ruta, dimensiones)? == capa);
    fs::write(&ruta, b"truncado")?;
    assert!(abrir_proyecto(&ruta, dimensiones).is_err());
    assert!(recuperar_proyecto(&ruta, dimensiones)? == capa);
    assert_eq!(fs::read(&ruta)?, b"truncado");
    Ok(())
}

#[test]
fn rechazar_cambios_externos_y_respaldo_ajeno() -> Resultado {
    let dir = tempdir()?;
    let ruta = dir.path().join("prueba.trazo");
    let respaldo = ruta.with_extension("trazo.bak");
    let mut capa = Capa::crear(Dimensiones::crear(128, 128)?);
    let vacia = capa.clone();
    capa.escribir_pixel(1, 1, [9; 4])?;
    guardar_proyecto(&ruta, &capa, None, || false)?;
    let original = fs::read(&ruta)?;
    assert!(guardar_proyecto(&ruta, &vacia, None, || false).is_err());
    assert!(guardar_proyecto(&ruta, &vacia, Some(&vacia), || false).is_err());
    assert!(guardar_proyecto(&ruta, &vacia, Some(&capa), || true).is_err());
    assert!(!respaldo.try_exists()?);
    fs::write(&respaldo, b"ajeno")?;
    assert!(guardar_proyecto(&ruta, &vacia, Some(&capa), || false).is_err());
    assert_eq!(fs::read(&respaldo)?, b"ajeno");
    assert_eq!(fs::read(&ruta)?, original);
    assert_eq!(dir.path().read_dir()?.count(), 2);
    Ok(())
}

#[test]
fn rechazar_archivo_truncado_corrupto_o_incompatible() -> Resultado {
    let dir = tempdir()?;
    let ruta = dir.path().join("prueba.trazo");
    let dimensiones = Dimensiones::crear(129, 1)?;
    let mut capa = Capa::crear(dimensiones);
    capa.escribir_pixel(0, 0, [255; 4])?;
    capa.escribir_pixel(128, 0, [255; 4])?;
    guardar_proyecto(&ruta, &capa, None, || false)?;
    assert!(abrir_proyecto(&ruta, Dimensiones::crear(128, 1)?).is_err());
    let original = fs::read(&ruta)?;
    for n in [0, 7, 19, 24, original.len() - 1] {
        fs::write(&ruta, &original[..n])?;
        assert!(abrir_proyecto(&ruta, dimensiones).is_err());
    }
    for (posicion, valor) in [(6, 2), (16, 255), (20, 3), (28, 0), (39, 0), (40, 1)] {
        let mut datos = original.clone();
        datos[posicion] = valor;
        let fin = datos.len() - 4;
        let suma = crc32fast::hash(&datos[..fin]);
        datos[fin..].copy_from_slice(&suma.to_le_bytes());
        fs::write(&ruta, datos)?;
        assert!(abrir_proyecto(&ruta, dimensiones).is_err());
    }
    let mut datos = original;
    datos[36] ^= 1;
    fs::write(&ruta, datos)?;
    assert!(abrir_proyecto(&ruta, dimensiones).is_err());
    Ok(())
}

#[test]
fn interrumpir_antes_de_publicar() -> Resultado {
    const MARCA: &str = "TRAZO_PRUEBA_INTERRUPCION";
    let dimensiones = Dimensiones::crear(128, 128)?;
    let base = Capa::crear(dimensiones);
    if std::env::var_os(MARCA).is_some() {
        let mut nueva = base.clone();
        nueva.escribir_pixel(0, 0, [255; 4])?;
        guardar_proyecto(
            std::path::Path::new("obra.trazo"),
            &nueva,
            Some(&base),
            || std::process::exit(73),
        )?;
        return Err("No se interrumpió el proceso".into());
    }
    let dir = tempdir()?;
    let ruta = dir.path().join("obra.trazo");
    guardar_proyecto(&ruta, &base, None, || false)?;
    let estado = std::process::Command::new(std::env::current_exe()?)
        .args(["--exact", "interrumpir_antes_de_publicar"])
        .env(MARCA, "1")
        .current_dir(dir.path())
        .status()?;
    assert_eq!(estado.code(), Some(73));
    assert!(abrir_proyecto(&ruta, dimensiones)? == base);
    Ok(())
}

#[test]
fn guardar_capas_sin_aplanar_y_recuperar_ambos_formatos() -> Resultado {
    use trazo_core::{AccionCapa, Capas, Documento, Editor, SinCompresion};
    use trazo_io::{abrir_capas, guardar_capas, recuperar_capas};
    let dir = tempdir()?;
    let ruta = dir.path().join("capas.trazo");
    let dimensiones = Dimensiones::crear(512, 320)?;
    let mut capa = Capa::crear(dimensiones);
    capa.escribir_pixel(511, 319, [7, 8, 9, 127])?;
    guardar_proyecto(&ruta, &capa, None, || false)?;
    let original = abrir_capas(&ruta, dimensiones)?;
    assert!(original == Capas::inicial(capa));
    let mut editor = Editor::crear(
        Documento::desde_capas(original.clone()),
        SinCompresion,
        1024 * 1024,
    );
    let id = editor.documento().primero();
    editor.cambiar_capa(id, AccionCapa::Crear)?;
    editor.trazar(id, [(0, 0, [33; 4])])?;
    editor.cambiar_capa(id, AccionCapa::Bajar)?;
    editor.cambiar_capa(id, AccionCapa::AlternarVisibilidad)?;
    editor.cambiar_capa(id, AccionCapa::CambiarOpacidad(99))?;
    let capas = editor.documento().capas(id)?;
    guardar_capas(&ruta, capas, Some(&original), || false)?;
    assert!(abrir_capas(&ruta, dimensiones)? == *capas);
    assert!(abrir_proyecto(&ruta, dimensiones).is_err());
    assert!(recuperar_capas(&ruta, dimensiones)? == original);
    let datos = fs::read(&ruta)?;
    guardar_capas(&ruta, &original, Some(capas), || false)?;
    assert!(recuperar_capas(&ruta, dimensiones)? == *capas);
    for (indice, valor) in [(8, 17), (12, 0), (16, 1), (20, 3), (22, 255)] {
        let mut corrupto = datos.clone();
        corrupto[indice] = valor;
        let fin = corrupto.len() - 4;
        let suma = crc32fast::hash(&corrupto[..fin]);
        corrupto[fin..].copy_from_slice(&suma.to_le_bytes());
        fs::write(&ruta, corrupto)?;
        assert!(abrir_capas(&ruta, dimensiones).is_err());
    }
    Ok(())
}

#[test]
fn guardar_y_recuperar_capas_avanzadas_formato_3() -> Resultado {
    use trazo_core::{
        AccionCapa, Documento, Editor, Exposicion, IdCarpeta, ModoMezcla, SinCompresion,
    };
    use trazo_io::{abrir_capas, guardar_capas, recuperar_capas};
    let dir = tempdir()?;
    let ruta = dir.path().join("avanzado.trazo");
    let dimensiones = Dimensiones::crear(128, 128)?;
    let mut editor = Editor::crear(Documento::crear(dimensiones), SinCompresion, 1024 * 1024);
    let id = editor.documento().primero();
    editor.trazar(id, [(0, 0, [10, 20, 30, 255])])?;
    let base_v1 = editor.documento().capas(id)?.clone();
    guardar_capas(&ruta, &base_v1, None, || false)?;

    editor.cambiar_capa(id, AccionCapa::Crear)?;
    editor.trazar(id, [(0, 0, [200, 100, 50, 180])])?;
    editor.cambiar_capa(id, AccionCapa::CambiarModo(ModoMezcla::LuzSuave))?;
    editor.cambiar_capa(id, AccionCapa::AlternarRecorte)?;
    editor.cambiar_capa(id, AccionCapa::AsignarCarpeta(Some(IdCarpeta(2))))?;
    editor.cambiar_capa(
        id,
        AccionCapa::CambiarExposicion(Some(Exposicion::crear(1, 8)?)),
    )?;
    let avanzado = editor.documento().capas(id)?.clone();

    guardar_capas(&ruta, &avanzado, Some(&base_v1), || false)?;
    assert!(abrir_capas(&ruta, dimensiones)? == avanzado);
    assert!(abrir_proyecto(&ruta, dimensiones).is_err());
    assert!(recuperar_capas(&ruta, dimensiones)? == base_v1);

    // Guardar una versión posterior preserva formato 3 en el respaldo .trazo.bak.
    guardar_capas(&ruta, &base_v1, Some(&avanzado), || false)?;
    assert!(recuperar_capas(&ruta, dimensiones)? == avanzado);
    Ok(())
}

#[test]
fn conservar_secuencia_fps_y_respaldo_sin_aplanar() -> Resultado {
    use trazo_core::{Animacion, Capas, Documento};
    use trazo_io::{abrir_animacion, abrir_capas, guardar_animacion, recuperar_animacion};
    let dir = tempdir()?;
    let ruta = dir.path().join("ciclo.trazo");
    let d = Dimensiones::crear(512, 320)?;
    let mut capa = Capa::crear(d);
    capa.escribir_pixel(0, 0, [255; 4])?;
    let imagen = Capas::inicial(capa);
    let copia = Animacion::crear(vec![imagen.clone(); 1440], 12)?;
    guardar_animacion(&ruta, &copia, None, || false)?;
    assert!(fs::metadata(&ruta)?.len() < 80 * 1024);
    assert!(abrir_capas(&ruta, d).is_err());
    let leida = abrir_animacion(&ruta, d)?;
    assert!(leida == copia);
    let mut doc = Documento::desde_animacion(&leida);
    let ultimo = doc.fotograma(1439)?;
    doc.editar_capa(ultimo)?.escribir_pixel(0, 0, [1; 4])?;
    let modificada = doc.capturar(30)?;
    assert!(guardar_animacion(&ruta, &modificada, Some(&copia), || true).is_err());
    assert!(abrir_animacion(&ruta, d)? == copia);
    guardar_animacion(&ruta, &modificada, Some(&copia), || false)?;
    assert!(abrir_animacion(&ruta, d)? == modificada);
    assert!(recuperar_animacion(&ruta, d)? == copia);
    let original = fs::read(&ruta)?;
    for (i, valor) in [(8, 0u32), (12, 1441), (16, 0), (16, u32::MAX)] {
        let mut bytes = original.clone();
        bytes[i..i + 4].copy_from_slice(&valor.to_le_bytes());
        let n = bytes.len() - 4;
        let crc = crc32fast::hash(&bytes[..n]);
        bytes[n..].copy_from_slice(&crc.to_le_bytes());
        fs::write(&ruta, bytes)?;
        assert!(abrir_animacion(&ruta, d).is_err());
    }
    assert!(Animacion::crear(vec![imagen], 121).is_err());
    Ok(())
}

#[test]
fn recuperar_pistas_y_rechazar_marcas_invalidas() -> Resultado {
    use trazo_core::{Documento, Editor, Marca, SinCompresion};
    use trazo_io::{abrir_animacion, guardar_animacion, recuperar_animacion};
    let dir = tempdir()?;
    let ruta = dir.path().join("pistas.trazo");
    let d = Dimensiones::crear(512, 320)?;
    let doc = Documento::crear(d);
    let id = doc.primero();
    let mut e = Editor::crear(doc, SinCompresion, 1024 * 1024);
    let fija = e.documento().capturar(24)?;
    let otro = e.crear_pista(id)?;
    let fin = e.crear_fotograma(id)?;
    e.cambiar_marca(
        id,
        Marca {
            espacio: 3,
            ..Marca::default()
        },
    )?;
    e.cambiar_marca(
        otro,
        Marca {
            pista: 1,
            oculta: true,
            ..Marca::default()
        },
    )?;
    e.cambiar_marca(
        fin,
        Marca {
            unir: true,
            ..Marca::default()
        },
    )?;
    let montaje = e.documento().capturar(30)?;
    guardar_animacion(&ruta, &montaje, None, || false)?;
    assert!(abrir_animacion(&ruta, d)? == montaje);
    let original = fs::read(&ruta)?;
    assert_eq!(original[6], 5);
    guardar_animacion(&ruta, &fija, Some(&montaje), || false)?;
    assert!(recuperar_animacion(&ruta, d)? == montaje);
    for (indice, valor) in [(16, 1), (17, 1), (17, 4), (19, 255)] {
        let mut bytes = original.clone();
        bytes[indice] = valor;
        let n = bytes.len() - 4;
        let crc = crc32fast::hash(&bytes[..n]);
        bytes[n..].copy_from_slice(&crc.to_le_bytes());
        fs::write(&ruta, bytes)?;
        assert!(abrir_animacion(&ruta, d).is_err());
    }
    Ok(())
}

#[test]
fn conservar_poses_y_respaldo() -> Resultado {
    use trazo_core::{Capas, Deformacion, EntradaCapa, IdCapa, TipoDeformacion};
    use trazo_io::{abrir_capas, guardar_capas, recuperar_capas};
    let dir = tempdir()?;
    let ruta = dir.path().join("poses.trazo");
    let d = Dimensiones::crear(512, 320)?;
    let mut lista = vec![EntradaCapa::nueva(IdCapa(1), Capa::crear(d))];
    for tipo in [
        TipoDeformacion::Malla {
            columnas: 12,
            filas: 12,
            bicubica: true,
        },
        TipoDeformacion::Curva { radio: 100 },
    ] {
        let mut capa = EntradaCapa::nueva(IdCapa(lista.len() as u32 + 1), Capa::crear(d));
        capa.deformacion = Some(Deformacion::crear(d, tipo)?.mover(&[1], [-3, 2])?);
        lista.push(capa);
    }
    let capas = Capas::reconstruir(lista, IdCapa(2))?;
    guardar_capas(&ruta, &capas, None, || false)?;
    assert!(abrir_capas(&ruta, d)? == capas);
    guardar_capas(&ruta, &Capas::inicial(Capa::crear(d)), Some(&capas), || {
        false
    })?;
    assert!(recuperar_capas(&ruta, d)? == capas);
    Ok(())
}

#[test]
fn reabrir_intermedios_en_orden_temporal() -> Resultado {
    use trazo_core::{
        AccionCapa, Deformacion, Documento, Editor, Interpolacion, SinCompresion, TipoDeformacion,
    };
    use trazo_io::{abrir_animacion, guardar_animacion};
    let dir = tempdir()?;
    let ruta = dir.path().join("intermedios.trazo");
    let d = Dimensiones::crear(512, 320)?;
    let p = Deformacion::crear(d, TipoDeformacion::Curva { radio: 120 })?;
    let mut doc = Documento::crear(d);
    let a = doc.primero();
    doc.editar_capa(a)?.escribir_pixel(256, 160, [255; 4])?;
    let mut e = Editor::crear(doc, SinCompresion, 1 << 20);
    e.cambiar_capa(a, AccionCapa::Deformar(Some(p.clone())))?;
    let b = e.duplicar_fotograma(a)?;
    e.cambiar_capa(b, AccionCapa::Deformar(Some(p.mover(&[1], [0, 12])?)))?;
    e.interpolar(a, b, 3, Interpolacion::Lineal, false)?;
    let base = e.documento().capturar(24)?;
    guardar_animacion(&ruta, &base, None, || false)?;
    let abierto = abrir_animacion(&ruta, d)?;
    assert!(e.documento().coincide(&abierto, 24));
    for (i, c) in abierto.fotogramas().iter().enumerate() {
        assert_eq!(
            c.activa().deformacion.as_ref(),
            Some(&p.mover(&[1], [0, i16::try_from(i)? * 3])?)
        );
    }
    Ok(())
}

#[test]
fn guardar_inserciones_en_orden_de_tiempo() -> Resultado {
    use trazo_core::{Documento, Editor, Marca, SinCompresion};
    use trazo_io::{abrir_animacion, guardar_animacion};

    let dim = Dimensiones::crear(4, 4)?;
    let doc = Documento::crear(dim);
    let origen = doc.primero();
    let mut editor = Editor::crear(doc, SinCompresion, 1 << 20);
    editor.trazar(origen, [(0, 0, [12, 40, 90, 255])])?;
    let otra = editor.crear_pista(origen)?;
    editor.trazar(otra, [(2, 0, [40, 12, 90, 255])])?;
    editor.cambiar_marca(
        origen,
        Marca {
            espacio: 2,
            ..Marca::default()
        },
    )?;
    let destino = editor.insertar_fotograma(origen, false)?;
    assert_eq!(editor.documento().posicion(destino)?, 0);
    let hueco = editor.ocupar_hueco(0, 2)?;
    editor.mover_entre_pistas(hueco, 1, 0, true)?;
    let instantanea = editor.documento().capturar(24)?;
    let dir = tempdir()?;
    let ruta = dir.path().join("montaje.trazo");
    guardar_animacion(&ruta, &instantanea, None, || false)?;
    let lectura = abrir_animacion(&ruta, dim)?;
    assert!(lectura == instantanea);
    let doc = Documento::desde_animacion(&lectura);
    assert_eq!(doc.duracion(0), 3);
    let id = doc.en_tiempo(0, 1).ok_or("Falta el dibujo original")?;
    let nuevo = doc.en_tiempo(1, 1).ok_or("Falta el dibujo trasladado")?;
    assert_eq!(doc.en_tiempo(0, 2), None);
    assert_eq!(doc.obtener_capa(nuevo)?.leer_pixel(0, 0)?, [0; 4]);
    assert_eq!(doc.obtener_capa(id)?.leer_pixel(0, 0)?, [12, 40, 90, 255]);
    Ok(())
}

#[test]
fn guardar_capa_bloqueada_y_conservar_historial() -> Resultado {
    use trazo_core::{AccionCapa, Documento, Editor, Error, SinCompresion};
    use trazo_io::{abrir_capas, guardar_capas, recuperar_capas};
    let d = Dimensiones::crear(16, 16)?;
    let mut editor = Editor::crear(Documento::crear(d), SinCompresion, 1024 * 1024);
    let id = editor.documento().primero();
    editor.trazar(id, [(2, 3, [10, 20, 30, 255])])?;
    let libre = editor.documento().capas(id)?.clone();
    editor.cambiar_capa(id, AccionCapa::AlternarBloqueo)?;
    assert_eq!(
        editor.trazar(id, [(2, 3, [0; 4])]),
        Err(Error::CapaInvalida)
    );
    let bloqueada = editor.documento().capas(id)?.clone();
    let dir = tempdir()?;
    let ruta = dir.path().join("protegida.trazo");
    guardar_capas(&ruta, &bloqueada, None, || false)?;
    assert!(abrir_capas(&ruta, d)? == bloqueada);
    assert!(editor.deshacer()?);
    assert!(editor.documento().capas(id)? == &libre);
    assert!(editor.rehacer()?);
    assert!(editor.documento().capas(id)? == &bloqueada);
    guardar_capas(&ruta, &libre, Some(&bloqueada), || false)?;
    assert!(recuperar_capas(&ruta, d)? == bloqueada);
    Ok(())
}

#[test]
fn reabrir_camino_y_conservar_el_dibujo_base() -> Resultado {
    use trazo_core::{
        AccionCapa, Camino, Deformacion, Documento, Editor, Interpolacion, Movimiento,
        SinCompresion, TipoDeformacion,
    };
    use trazo_io::{abrir_capas, guardar_capas};
    let d = Dimensiones::crear(32, 32)?;
    let mut editor = Editor::crear(Documento::crear(d), SinCompresion, 1024 * 1024);
    let id = editor.documento().primero();
    editor.trazar(id, [(7, 9, [30, 60, 90, 255])])?;
    let camino = Movimiento::crear(2, 6, Camino::Circulo(12), Interpolacion::Lineal)?;
    assert_eq!(camino.desplazamiento(2), Some([0, 0]));
    assert_eq!(camino.desplazamiento(3), Some([12, 12]));
    assert_eq!(camino.desplazamiento(6), Some([0, 0]));
    let pose = Deformacion::crear(
        d,
        TipoDeformacion::Malla {
            columnas: 1,
            filas: 1,
            bicubica: false,
        },
    )?
    .mover(&[1], [4, 1])?;
    editor.cambiar_capa(id, AccionCapa::Deformar(Some(pose)))?;
    let dir = tempdir()?;
    let cuadro = Movimiento::crear(2, 6, Camino::Cuadro([-12, 8]), Interpolacion::Suave)?;
    let libre = Movimiento::crear(
        2,
        6,
        Camino::Libre(trazo_core::RutaLibre::crear(&[[0, 0], [9, 2], [1, 9]])?),
        Interpolacion::Lineal,
    )?;
    for (nombre, movimiento) in [
        ("libre", libre),
        ("circulo", camino.clone()),
        ("cuadro", cuadro),
    ] {
        editor.cambiar_capa(id, AccionCapa::Enlazar(Some(movimiento)))?;
        let original = editor.documento().capas(id)?;
        let ruta = dir.path().join(format!("{nombre}.trazo"));
        guardar_capas(&ruta, original, None, || false)?;
        assert!(abrir_capas(&ruta, d)? == *original);
    }
    assert!(editor.deshacer()?);
    assert_eq!(
        editor.documento().capas(id)?.activa().movimiento.as_ref(),
        Some(&camino)
    );
    Ok(())
}
