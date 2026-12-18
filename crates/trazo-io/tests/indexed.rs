#![forbid(unsafe_code)]
//! @file indexed.rs
//! @brief Guardado incremental, integridad y recuperación.

use std::fs;
use std::io::ErrorKind;

use tempfile::tempdir;
use trazo_core::{Animacion, BloqueRaster, Capa, Capas, Dimensiones};
use trazo_io::{
    abrir_animacion, abrir_fotograma, autoguardar, guardar_animacion, guardar_incremental,
    importar_legacy, recuperar_animacion, recuperar_autoguardado,
};

type Resultado = Result<(), Box<dyn std::error::Error>>;

#[test]
fn conservar_revision_ante_cancelacion_y_ranura_rota() -> Resultado {
    let dir = tempdir()?;
    let ruta = dir.path().join("a.trazo");
    let d = Dimensiones::crear(256, 128)?;
    let mut capa = Capa::crear(d);
    capa.escribir_pixel(0, 0, [1; 4])?;
    let a = Animacion::from(Capas::inicial(capa.clone()));
    capa.escribir_pixel(128, 0, [2; 4])?;
    let b = Animacion::from(Capas::inicial(capa));
    guardar_incremental(&ruta, &a, None, || false)?;
    let original = fs::read(&ruta)?;
    assert_eq!(
        guardar_incremental(&ruta, &b, Some(&a), || true)
            .err()
            .map(|e| e.kind()),
        Some(ErrorKind::Interrupted)
    );
    assert_eq!(fs::read(&ruta)?, original);
    guardar_incremental(&ruta, &b, Some(&a), || false)?;
    assert!(abrir_animacion(&ruta, d)? == b);
    assert!(recuperar_animacion(&ruta, d)? == a);
    assert!(guardar_incremental(&ruta, &a, Some(&a), || false).is_err());
    let mut datos = fs::read(&ruta)?;
    assert_eq!(&datos[48..original.len()], &original[48..]);
    datos[8] ^= 1;
    fs::write(&ruta, &datos)?;
    assert!(abrir_animacion(&ruta, d)? == a);
    datos[48] ^= 1;
    fs::write(&ruta, datos)?;
    assert!(abrir_animacion(&ruta, d).is_err());
    Ok(())
}

#[test]
fn compartir_bloques_y_abrir_solo_un_dibujo() -> Resultado {
    let dir = tempdir()?;
    let ruta = dir.path().join("b.trazo");
    let d = Dimensiones::crear(256, 128)?;
    let mut capa = Capa::crear(d);
    capa.escribir_pixel(7, 0, [255; 4])?;
    let a = Capas::inicial(capa.clone());
    capa.escribir_pixel(7, 0, [10; 4])?;
    let b = Capas::inicial(capa);
    let mut fotos = vec![a.clone(); 1100];
    fotos[1] = b.clone();
    let animacion = Animacion::crear(fotos, 30)?;
    guardar_incremental(&ruta, &animacion, None, || false)?;
    let mut datos = fs::read(&ruta)?;
    assert_eq!(datos[6], 7);
    assert!(datos.len() < 16 * 1024);
    assert!(abrir_animacion(&ruta, d)? == animacion);
    assert!(abrir_fotograma(&ruta, d, 1099)? == a);
    assert!(abrir_fotograma(&ruta, d, 1100).is_err());
    datos[48] ^= 1;
    fs::write(&ruta, datos)?;
    assert!(abrir_fotograma(&ruta, d, 1)? == b);
    assert!(abrir_fotograma(&ruta, d, 0).is_err());
    Ok(())
}

#[test]
fn separar_autoguardado_y_migrar_sin_perder_respaldo() -> Resultado {
    let dir = tempdir()?;
    let ruta = dir.path().join("c.trazo");
    let d = Dimensiones::crear(1, 1)?;
    let mut capa = Capa::crear(d);
    let a = Animacion::from(Capas::inicial(capa.clone()));
    capa.escribir_pixel(0, 0, [42; 4])?;
    let b = Animacion::from(Capas::inicial(capa));
    guardar_animacion(&ruta, &a, None, || false)?;
    autoguardar(&ruta, &b, None)?;
    assert!(autoguardar(&ruta, &a, None).is_err());
    assert!(abrir_animacion(&ruta, d)? == a);
    assert!(recuperar_autoguardado(&ruta, d)? == b);
    #[cfg(windows)]
    {
        let reserva = ruta.with_extension("trazo.lock");
        fs::write(&reserva, b"ocupado")?;
        assert!(guardar_incremental(&ruta, &b, Some(&a), || false).is_err());
        assert_eq!(fs::read(&reserva)?, b"ocupado");
        fs::remove_file(reserva)?;
    }
    guardar_incremental(&ruta, &b, Some(&a), || false)?;
    assert!(!ruta.with_extension("trazo.lock").try_exists()?);
    assert!(recuperar_animacion(&ruta, d)? == a);
    assert!(abrir_animacion(&ruta, d)? == b);
    autoguardar(&ruta, &a, Some(&b))?;
    assert!(recuperar_autoguardado(&ruta, d)? == a);
    Ok(())
}

#[test]
fn importar_png_incrustado_sin_tocar_original() -> Resultado {
    let dir = tempdir()?;
    let ruta = dir.path().join("antiguo.json");
    let d = Dimensiones::crear(1, 1)?;
    let json = r#"{"app":"trazo","version":2,"w":1,"h":1,"fps":24,"channels":[{"visible":true,"items":[{"type":"frame","duration":1,"layers":[{"png":"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGPgEpFrAAABJQC97kY5HgAAAABJRU5ErkJggg==","visible":true,"clip":false,"blend":"source-over","opacity":80}]}]}]}"#;
    fs::write(&ruta, json)?;
    let a = importar_legacy(&ruta, d)?;
    let capa = a.fotogramas()[0].activa();
    assert_eq!(capa.pixeles.leer_pixel(0, 0)?, [10, 20, 30, 128]);
    assert_eq!(capa.opacidad, 204);
    assert_eq!(fs::read_to_string(&ruta)?, json);
    fs::write(&ruta, json.replace("data:image/png;base64,", "https://"))?;
    assert!(importar_legacy(&ruta, d).is_err());
    Ok(())
}

#[test]
#[ignore = "Escribe más de 64 MiB en disco"]
fn superar_limite_anterior_con_bloques_unicos() -> Resultado {
    let dir = tempdir()?;
    let ruta = dir.path().join("grande.trazo");
    let d = Dimensiones::crear(4224, 4096)?;
    let mut capa = Capa::crear(d);
    for i in 0..1025u32 {
        let [a, b, ..] = i.to_le_bytes();
        let mut pixeles = vec![[1, 2, 3, 255]; 128 * 128];
        pixeles[0] = [a, b, 5, 255];
        capa.enlazar(i % 33, i / 33, &BloqueRaster::crear(pixeles)?)?;
    }
    let base = Animacion::from(Capas::inicial(capa));
    guardar_animacion(&ruta, &base, None, || false)?;
    let bytes = fs::metadata(&ruta)?.len();
    println!("archivo={bytes} bytes");
    assert!(bytes > 64 << 20);
    assert!(abrir_animacion(&ruta, d)? == base);
    Ok(())
}
