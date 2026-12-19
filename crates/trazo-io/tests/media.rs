#![forbid(unsafe_code)]
//! @file media.rs
//! @brief Contratos de color, tiempo y publicación de archivos.

use std::fs::File;
use std::io::{self, BufReader};

use tempfile::tempdir;
use trazo_core::Dimensiones;
use trazo_io::{exportar, importar_imagen};

#[test]
fn conservar_rgba_y_detectar_formato_por_firma() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let d = Dimensiones::crear(2, 1)?;
    for formato in ["png", "webp", "jpeg"] {
        let salida = dir.path().join(format!("origen.{formato}"));
        let pixeles = [[30, 90, 170, 127]; 2];
        exportar(&salida, d, 24, 1, |_| Ok(pixeles.to_vec()), || false)?;
        let ruta = dir.path().join("sin_extension");
        std::fs::rename(salida, &ruta)?;
        let capa = importar_imagen(&ruta, None)?;
        assert_eq!(capa.dimensiones(), d);
        let pixel = capa.leer_pixel(1, 0)?;
        if formato == "jpeg" {
            assert_eq!(pixel[3], 255);
            assert!(pixel[0].abs_diff(143) <= 3);
        } else {
            assert_eq!(pixel, pixeles[1]);
        }
        assert!(importar_imagen(&ruta, Some(Dimensiones::crear(1, 1)?)).is_err());
        std::fs::remove_file(ruta)?;
    }
    Ok(())
}

#[test]
fn respetar_tiempo_y_transparencia_gif() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let ruta = dir.path().join("tiempo.gif");
    let d = Dimensiones::crear(2, 1)?;
    exportar(
        &ruta,
        d,
        24,
        3,
        |i| {
            Ok(vec![
                [255, 0, 0, 255],
                [0, 255, 0, if i == 0 { 255 } else { 0 }],
            ])
        },
        || false,
    )?;
    let mut opciones = gif::DecodeOptions::new();
    opciones.set_color_output(gif::ColorOutput::RGBA);
    let mut gif = opciones.read_info(BufReader::new(File::open(ruta)?))?;
    for (i, demora) in [4, 4, 5].into_iter().enumerate() {
        let cuadro = gif
            .read_next_frame()?
            .ok_or_else(|| io::Error::other("Falta fotograma"))?;
        assert_eq!(cuadro.delay, demora);
        assert_eq!(&cuadro.buffer[..4], &[255, 0, 0, 255]);
        assert_eq!(cuadro.buffer[7], if i == 0 { 255 } else { 0 });
    }
    assert!(gif.read_next_frame()?.is_none());
    Ok(())
}

#[test]
fn cancelar_sin_publicar_ni_modificar_archivos() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let ruta = dir.path().join("dibujo.png");
    let d = Dimensiones::crear(1, 1)?;
    let parar = std::cell::Cell::new(false);
    let error = exportar(
        &ruta,
        d,
        24,
        1,
        |_| {
            parar.set(true);
            Ok(vec![[0; 4]])
        },
        || parar.get(),
    );
    assert_eq!(
        error.err().map(|e| e.kind()),
        Some(io::ErrorKind::Interrupted)
    );
    assert_eq!(dir.path().read_dir()?.count(), 0);
    std::fs::write(&ruta, b"original")?;
    assert!(exportar(&ruta, d, 24, 1, |_| Ok(vec![[0; 4]]), || false).is_err());
    assert_eq!(std::fs::read(ruta)?, b"original");
    Ok(())
}

#[test]
#[ignore = "requiere bsdtar, ffmpeg con libx264 y ffprobe"]
fn verificar_secuencia_y_video() -> Result<(), Box<dyn std::error::Error>> {
    use std::process::Command;

    let dir = tempdir()?;
    let d = Dimensiones::crear(3, 5)?;
    let zip = dir.path().join("secuencia.zip");
    let mp4 = dir.path().join("animacion.mp4");
    let render = |i| {
        Ok(vec![
            if i == 0 {
                [255, 0, 0, 255]
            } else {
                [0, 255, 0, 255]
            };
            15
        ])
    };
    exportar(&zip, d, 12, 2, render, || false)?;
    let lista = Command::new("bsdtar").arg("-tf").arg(&zip).output()?;
    assert!(lista.status.success());
    assert_eq!(lista.stdout, b"frame_000000.png\nframe_000001.png\n");
    for (i, color) in [[255, 0, 0, 255], [0, 255, 0, 255]].into_iter().enumerate() {
        let datos = Command::new("bsdtar")
            .arg("-xOf")
            .arg(&zip)
            .arg(format!("frame_{i:06}.png"))
            .output()?;
        assert!(datos.status.success());
        let imagen = image::load_from_memory_with_format(&datos.stdout, image::ImageFormat::Png)?
            .into_rgba8();
        assert_eq!(imagen.dimensions(), (3, 5));
        assert!(imagen.pixels().all(|p| p.0 == color));
    }
    exportar(&mp4, d, 12, 2, render, || false)?;
    let info = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-count_frames",
            "-show_entries",
            "stream=width,height,r_frame_rate,nb_read_frames,duration",
            "-of",
            "default=noprint_wrappers=1",
        ])
        .arg(&mp4)
        .output()?;
    assert!(info.status.success());
    let info = String::from_utf8(info.stdout)?;
    for esperado in [
        "width=3",
        "height=5",
        "r_frame_rate=12/1",
        "nb_read_frames=2",
        "duration=0.166667",
    ] {
        assert!(info.lines().any(|l| l == esperado), "{info}");
    }
    Ok(())
}

#[test]
fn importar_punta_por_alfa_o_luminosidad() -> Result<(), Box<dyn std::error::Error>> {
    let directorio = tempdir()?;
    let ruta = directorio.path().join("punta.png");
    let d = Dimensiones::crear(3, 1)?;
    let sello = trazo_core::Muestra {
        x: 4,
        y: 6,
        radio_px: 2,
    };
    for pixeles in [
        [[20, 30, 40, 255], [255, 255, 255, 128], [0, 0, 0, 0]],
        [[0, 0, 0, 255], [127, 127, 127, 255], [255, 255, 255, 255]],
    ] {
        exportar(&ruta, d, 24, 1, |_| Ok(pixeles.to_vec()), || false)?;
        let punta = trazo_io::importar_punta(&ruta)?;
        assert_eq!([3, 4, 5].map(|x| punta.alfa(sello, x, 6)), [255, 128, 0]);
        assert_eq!(punta.alfa(sello, 4, 5), 0);
        assert_eq!(
            [0, 1, 2, 3, 4, 5].map(|x| punta.patron(x, 9)),
            [255, 128, 0, 255, 128, 0]
        );
        std::fs::remove_file(&ruta)?;
    }
    let grande = Dimensiones::crear(257, 1)?;
    exportar(
        &ruta,
        grande,
        24,
        1,
        |_| Ok(vec![[0, 0, 0, 255]; 257]),
        || false,
    )?;
    assert!(trazo_io::importar_punta(&ruta).is_err());
    Ok(())
}
