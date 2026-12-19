//! @file media.rs
//! @brief Importación raster y exportación de imágenes y secuencias.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Write};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

use image::{ColorType, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, Limits};
use tempfile::{NamedTempFile, tempdir_in};
use trazo_core::{Capa, Dimensiones, Pixel};

const MAX_PIXELES: u32 = 8192 * 8192;
const MAX_PUNTA_BYTES: u64 = 4 * 1024 * 1024;
const MAX_ENTRADA_BYTES: u64 = 256 * 1024 * 1024;

/// @brief Evita crear una consola al exportar desde la ventana de Windows.
fn comando_exportacion(programa: impl AsRef<std::ffi::OsStr>) -> Command {
    #[cfg(windows)]
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let comando = Command::new(programa);
    #[cfg(windows)]
    {
        let mut comando = comando;
        comando.creation_flags(CREATE_NO_WINDOW);
        comando
    }
    #[cfg(not(windows))]
    comando
}

fn invalido(mensaje: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, mensaje)
}

fn medir(d: Dimensiones) -> io::Result<usize> {
    let total = d.ancho_px() * d.alto_px();
    if total > MAX_PIXELES {
        return Err(invalido("La imagen supera el presupuesto de píxeles"));
    }
    Ok(total as usize)
}

fn decodificar_imagen(
    ruta: &Path,
    lienzo: Option<Dimensiones>,
    presupuesto: u64,
) -> io::Result<(Dimensiones, image::RgbaImage)> {
    if !std::fs::metadata(ruta)?.is_file() {
        return Err(invalido("Selecciona un archivo de imagen regular"));
    }
    let archivo = File::open(ruta)?;
    if archivo.metadata()?.len() > presupuesto {
        return Err(invalido("El archivo supera el límite de entrada"));
    }
    let mut lector = ImageReader::new(BufReader::new(archivo)).with_guessed_format()?;
    if !matches!(
        lector.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)
    ) {
        return Err(invalido("Se esperaba PNG, JPEG o WebP"));
    }
    let mut limites = Limits::default();
    limites.max_image_width = Some(lienzo.map_or(16384, Dimensiones::ancho_px));
    limites.max_image_height = Some(lienzo.map_or(16384, Dimensiones::alto_px));
    limites.max_alloc = Some(presupuesto);
    lector.limits(limites);
    let decodificador = lector.into_decoder().map_err(io::Error::other)?;
    let (ancho, alto) = decodificador.dimensions();
    let origen = Dimensiones::crear(ancho, alto).map_err(io::Error::other)?;
    medir(origen)?;
    if lienzo.is_some_and(|d| ancho > d.ancho_px() || alto > d.alto_px()) {
        return Err(invalido("La imagen no cabe en el lienzo"));
    }
    let datos = image::DynamicImage::from_decoder(decodificador)
        .map_err(io::Error::other)?
        .into_rgba8();
    Ok((origen, datos))
}

/// @brief Lee una punta de hasta 256 × 256. Una imagen opaca usa luminosidad invertida.
pub fn importar_punta(ruta: &Path) -> io::Result<trazo_core::PuntaPincel> {
    let maximo = trazo_core::RADIO_MAXIMO_PX;
    let limite = Dimensiones::crear(maximo, maximo).map_err(io::Error::other)?;
    let (d, datos) = decodificar_imagen(ruta, Some(limite), MAX_PUNTA_BYTES)?;
    let tiene_alfa = datos.pixels().any(|p| p.0[3] < 255);
    let mut alfa = Vec::new();
    alfa.try_reserve_exact(medir(d)?)
        .map_err(io::Error::other)?;
    alfa.extend(datos.pixels().map(|p| {
        let [r, g, b, a] = p.0.map(u16::from);
        if tiene_alfa {
            a as u8
        } else {
            (255 - ((54 * r + 183 * g + 19 * b + 128) >> 8)) as u8
        }
    }));
    trazo_core::PuntaPincel::crear(d, alfa).map_err(io::Error::other)
}

/// @brief Importa PNG, JPEG o WebP por firma como capa RGBA8.
/// @param lienzo Tamaño de destino opcional. Ancla la imagen arriba a la izquierda.
pub fn importar_imagen(ruta: &Path, lienzo: Option<Dimensiones>) -> io::Result<Capa> {
    let (origen, datos) = decodificar_imagen(ruta, lienzo, MAX_ENTRADA_BYTES)?;
    let destino = lienzo.unwrap_or(origen);
    let mut capa = Capa::crear(destino);
    for (x, y, pixel) in datos.enumerate_pixels() {
        if pixel.0 != [0; 4] {
            capa.escribir_pixel(x, y, pixel.0)
                .map_err(io::Error::other)?;
        }
    }
    Ok(capa)
}

fn escribir_imagen(
    salida: impl Write,
    formato: &str,
    d: Dimensiones,
    pixeles: &[Pixel],
) -> io::Result<()> {
    let (ancho, alto) = (d.ancho_px(), d.alto_px());
    let rgba = pixeles.as_flattened();
    match formato {
        "png" => image::codecs::png::PngEncoder::new(salida).write_image(
            rgba,
            ancho,
            alto,
            ColorType::Rgba8.into(),
        ),
        "webp" => image::codecs::webp::WebPEncoder::new_lossless(salida).write_image(
            rgba,
            ancho,
            alto,
            ColorType::Rgba8.into(),
        ),
        "jpg" | "jpeg" => {
            let mut rgb = Vec::new();
            rgb.try_reserve_exact(pixeles.len() * 3)
                .map_err(io::Error::other)?;
            for pixel in pixeles {
                rgb.extend(fondo_blanco(*pixel));
            }
            image::codecs::jpeg::JpegEncoder::new_with_quality(salida, 90).write_image(
                &rgb,
                ancho,
                alto,
                ColorType::Rgb8.into(),
            )
        }
        _ => {
            return Err(invalido(
                "Indica una extensión PNG, JPEG, WebP, GIF, ZIP o MP4",
            ));
        }
    }
    .map_err(io::Error::other)
}

fn fondo_blanco([r, g, b, a]: Pixel) -> [u8; 3] {
    [r, g, b]
        .map(|c| ((u16::from(c) * u16::from(a) + 255 * (255 - u16::from(a)) + 127) / 255) as u8)
}

fn comprobar_cancelacion(cancelada: &impl Fn() -> bool) -> io::Result<()> {
    if cancelada() {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Exportación cancelada",
        ));
    }
    Ok(())
}

fn esperar(mut hijo: Child, cancelar: &impl Fn() -> bool) -> io::Result<()> {
    let resultado = (|| {
        loop {
            comprobar_cancelacion(cancelar)?;
            if let Some(estado) = hijo.try_wait()? {
                return if estado.success() {
                    Ok(())
                } else {
                    Err(io::Error::other(format!(
                        "El codificador terminó con {estado}"
                    )))
                };
            }
            thread::sleep(Duration::from_millis(20));
        }
    })();
    if resultado.is_err() {
        drop(hijo.kill());
        drop(hijo.wait());
    }
    resultado
}

/// @brief Escribe un fotograma o una secuencia, sin sobrescribir archivos.
/// @param cantidad Tiempos de la secuencia. Los formatos estáticos solo usan el primero.
/// @param componer Proveedor RGBA8 por índice temporal.
pub fn exportar(
    ruta: &Path,
    d: Dimensiones,
    fps: u32,
    cantidad: usize,
    mut componer: impl FnMut(usize) -> io::Result<Vec<Pixel>>,
    cancelar: impl Fn() -> bool,
) -> io::Result<()> {
    let formato = ruta
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let directorio = ruta
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let total = medir(d)?;
    if !(1..=120).contains(&fps) || !(1..=trazo_core::MAX_FOTOGRAMAS).contains(&cantidad) {
        return Err(invalido("Frecuencia o duración fuera de rango"));
    }
    if ruta.try_exists()? {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "La salida ya existe",
        ));
    }
    let mut fotograma = |i| {
        comprobar_cancelacion(&cancelar)?;
        let pixeles = componer(i)?;
        if pixeles.len() != total {
            return Err(invalido("Longitud RGBA incorrecta"));
        }
        Ok(pixeles)
    };
    let mut temporal = NamedTempFile::new_in(directorio)?;
    match formato.as_str() {
        "gif" => {
            if fps > 100 {
                return Err(invalido("GIF admite hasta 100 FPS"));
            }
            let ancho = d.ancho_px() as u16;
            let alto = d.alto_px() as u16;
            let mut salida = BufWriter::new(temporal.as_file_mut());
            let mut gif =
                gif::Encoder::new(&mut salida, ancho, alto, &[]).map_err(io::Error::other)?;
            gif.set_repeat(gif::Repeat::Infinite)
                .map_err(io::Error::other)?;
            let tiempo = |i| (i * 100 + fps as usize / 2) / fps as usize;
            for i in 0..cantidad {
                let mut datos = fotograma(i)?;
                for p in &mut datos {
                    p[3] = if p[3] < 128 { 0 } else { 255 };
                }
                let mut cuadro =
                    gif::Frame::from_rgba_speed(ancho, alto, datos.as_flattened_mut(), 10);
                cuadro.delay = (tiempo(i + 1) - tiempo(i)) as u16;
                cuadro.dispose = gif::DisposalMethod::Background;
                gif.write_frame(&cuadro).map_err(io::Error::other)?;
            }
            gif.into_inner().map_err(io::Error::other)?.flush()?;
        }
        "zip" => {
            let carpeta = tempdir_in(directorio)?;
            #[cfg(windows)]
            let mut comando = comando_exportacion(
                std::env::var_os("SystemRoot")
                    .map(std::path::PathBuf::from)
                    .ok_or_else(|| invalido("Falta SystemRoot"))?
                    .join("System32/tar.exe"),
            );
            #[cfg(not(windows))]
            let mut comando = comando_exportacion("bsdtar");
            comando
                .current_dir(carpeta.path())
                .args(["--format", "zip", "-cf", "-", "--"]);
            for i in 0..cantidad {
                let nombre = format!("frame_{i:06}.png");
                let mut salida = BufWriter::new(File::create_new(carpeta.path().join(&nombre))?);
                escribir_imagen(&mut salida, "png", d, &fotograma(i)?)?;
                salida.flush()?;
                comando.arg(nombre);
            }
            esperar(comando.stdout(temporal.reopen()?).spawn()?, &cancelar)?;
        }
        "mp4" => {
            let tamano = format!("{}x{}", d.ancho_px(), d.alto_px());
            let salida = if d.ancho_px().is_multiple_of(2) && d.alto_px().is_multiple_of(2) {
                "yuv420p"
            } else {
                "yuv444p"
            };
            #[cfg(all(windows, feature = "embedded-encoder"))]
            let carpeta = tempfile::tempdir()?;
            #[cfg(all(windows, feature = "embedded-encoder"))]
            let programa = {
                let ruta = carpeta.path().join("ffmpeg.exe");
                File::create_new(&ruta)?
                    .write_all(include_bytes!("../../../encoder/ffmpeg.exe"))?;
                ruta
            };
            #[cfg(not(all(windows, feature = "embedded-encoder")))]
            let programa = "ffmpeg";
            let mut hijo = comando_exportacion(programa)
                .args([
                    "-hide_banner",
                    "-y",
                    "-loglevel",
                    "error",
                    "-f",
                    "rawvideo",
                    "-pixel_format",
                    "rgba",
                    "-video_size",
                    &tamano,
                    "-framerate",
                    &fps.to_string(),
                    "-i",
                    "pipe:0",
                    "-an",
                    "-c:v",
                    "libx264",
                    "-threads",
                    "2",
                    "-pix_fmt",
                    salida,
                    "-movflags",
                    "+faststart",
                    "-f",
                    "mp4",
                ])
                .arg(std::path::absolute(temporal.path())?)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()?;
            let escritura = (|| {
                let mut entrada = hijo
                    .stdin
                    .take()
                    .ok_or_else(|| io::Error::other("Falta la entrada del codificador"))?;
                for i in 0..cantidad {
                    let mut datos = fotograma(i)?;
                    for p in &mut datos {
                        let [r, g, b] = fondo_blanco(*p);
                        *p = [r, g, b, 255];
                    }
                    entrada.write_all(datos.as_flattened())?;
                }
                Ok::<(), io::Error>(())
            })();
            if escritura.is_err() {
                drop(hijo.kill());
                drop(hijo.wait());
            }
            escritura?;
            esperar(hijo, &cancelar)?;
        }
        _ => {
            let mut salida = BufWriter::new(temporal.as_file_mut());
            escribir_imagen(&mut salida, &formato, d, &fotograma(0)?)?;
            salida.flush()?;
        }
    }
    temporal.as_file().sync_all()?;
    comprobar_cancelacion(&cancelar)?;
    temporal.persist_noclobber(ruta).map_err(|e| e.error)?;
    Ok(())
}
