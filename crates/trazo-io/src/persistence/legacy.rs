//! @file legacy.rs
//! @brief Importación de dibujos rasterizados del JSON de TRAZO 6.9.

use std::fs::{self, File};
use std::io::{self, Cursor, Error, Read};
use std::path::Path;

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use trazo_core::{
    Animacion, Capa, Capas, Dimensiones, EntradaCapa, IdCapa, MAX_CAPAS, MAX_FOTOGRAMAS,
    MAX_PISTAS, Marca, ModoMezcla,
};

use super::invalido;

const MAX_JSON: u64 = 32 << 20;
const MAX_PIXELES: u64 = 64 << 20;

fn incompatible() -> Error {
    Error::new(
        io::ErrorKind::Unsupported,
        "Proyecto 6.9 con recursos o efectos no admitidos",
    )
}

fn numero(v: &Value) -> io::Result<u32> {
    u32::try_from(v.as_u64().ok_or_else(invalido)?).map_err(|_| invalido())
}

fn imagen(v: &Value, d: Dimensiones) -> io::Result<Capa> {
    let texto = v
        .as_str()
        .and_then(|s| s.strip_prefix("data:image/png;base64,"))
        .ok_or_else(invalido)?;
    let bytes = STANDARD.decode(texto).map_err(|_| invalido())?;
    let mut lector = png::Decoder::new(Cursor::new(bytes));
    lector.set_limits(png::Limits { bytes: 16 << 20 });
    lector.set_ignore_text_chunk(true);
    lector.set_ignore_iccp_chunk(true);
    let mut png = lector.read_info().map_err(|_| invalido())?;
    let info = png.info();
    if info.width != d.ancho_px()
        || info.height != d.alto_px()
        || info.color_type != png::ColorType::Rgba
        || info.bit_depth != png::BitDepth::Eight
        || info.interlaced
        || info.animation_control.is_some()
    {
        return Err(incompatible());
    }
    let mut capa = Capa::crear(d);
    for y in 0..d.alto_px() {
        let fila = png
            .next_row()
            .map_err(|_| invalido())?
            .ok_or_else(invalido)?;
        for (x, &pixel) in (0u32..).zip(fila.data().as_chunks::<4>().0) {
            if pixel[3] != 0 {
                capa.escribir_pixel(x, y, pixel).map_err(Error::other)?;
            }
        }
    }
    png.finish().map_err(|_| invalido())?;
    Ok(capa)
}

fn dibujo(f: &Value, d: Dimensiones, restantes: &mut u64) -> io::Result<Capas> {
    let lista = f["layers"].as_array().ok_or_else(invalido)?;
    if !(1..=MAX_CAPAS).contains(&lista.len()) || f["duration"] != 1 {
        return Err(incompatible());
    }
    let mut capas = Vec::with_capacity(lista.len());
    for (i, l) in lista.iter().enumerate() {
        if l["sketch"] == true
            || ["warp", "folder", "fx", "exposure"]
                .iter()
                .any(|k| !l[*k].is_null())
        {
            return Err(incompatible());
        }
        *restantes = restantes
            .checked_sub(u64::from(d.ancho_px()) * u64::from(d.alto_px()))
            .ok_or_else(invalido)?;
        let mut capa = EntradaCapa::nueva(IdCapa(i as u32 + 1), imagen(&l["png"], d)?);
        capa.visible = l["visible"].as_bool().ok_or_else(invalido)?;
        capa.bloqueada = l["locked"].as_bool().unwrap_or(false);
        capa.recortar = l["clip"].as_bool().ok_or_else(invalido)?;
        let opacidad = l["opacity"]
            .as_f64()
            .filter(|x| (0.0..=100.).contains(x))
            .ok_or_else(invalido)?;
        capa.opacidad = (opacidad * 255. / 100.).round() as u8;
        capa.modo = match l["blend"].as_str() {
            Some("source-over") => ModoMezcla::Normal,
            Some("multiply") => ModoMezcla::Multiplicar,
            Some("screen") => ModoMezcla::Trama,
            Some("overlay") => ModoMezcla::Superponer,
            Some("darken") => ModoMezcla::Oscurecer,
            Some("lighten") => ModoMezcla::Aclarar,
            Some("difference") => ModoMezcla::Diferencia,
            Some("exclusion") => ModoMezcla::Exclusion,
            Some("color-dodge") => ModoMezcla::Sobreexponer,
            Some("color-burn") => ModoMezcla::Subexponer,
            Some("hard-light") => ModoMezcla::LuzFuerte,
            Some("soft-light") => ModoMezcla::LuzSuave,
            _ => return Err(incompatible()),
        };
        capas.push(capa);
    }
    Capas::reconstruir(capas, IdCapa(1)).map_err(|_| invalido())
}

/// @brief Importa JSON versión 2 con PNG RGBA8 incrustados. El original queda intacto.
pub fn importar_legacy(ruta: &Path, d: Dimensiones) -> io::Result<Animacion> {
    if !fs::symlink_metadata(ruta)?.is_file() {
        return Err(invalido());
    }
    let mut datos = Vec::new();
    File::open(ruta)?
        .take(MAX_JSON + 1)
        .read_to_end(&mut datos)?;
    if datos.len() as u64 > MAX_JSON {
        return Err(invalido());
    }
    let raiz: Value = serde_json::from_slice(&datos).map_err(|_| invalido())?;
    if raiz["app"] != "trazo"
        || raiz["version"] != 2
        || numero(&raiz["w"])? != d.ancho_px()
        || numero(&raiz["h"])? != d.alto_px()
    {
        return Err(invalido());
    }
    if raiz["textures"].as_object().is_some_and(|t| !t.is_empty()) || raiz["bleedExpanded"] == true
    {
        return Err(incompatible());
    }
    let pistas = raiz["channels"].as_array().ok_or_else(invalido)?;
    if pistas.len() > usize::from(MAX_PISTAS) {
        return Err(invalido());
    }
    let mut fotos = Vec::new();
    let mut marcas = Vec::new();
    let mut restantes = MAX_PIXELES;
    for (pista, canal) in pistas.iter().enumerate() {
        let mut primera = true;
        let visible = canal["visible"].as_bool().ok_or_else(invalido)?;
        for item in canal["items"].as_array().ok_or_else(invalido)? {
            let grupo = match item["type"].as_str() {
                Some("frame") => std::slice::from_ref(item),
                Some("group") if item["spacer"] != true => {
                    item["frames"].as_array().ok_or_else(invalido)?.as_slice()
                }
                _ => return Err(incompatible()),
            };
            if grupo.is_empty() || grupo.len() > MAX_FOTOGRAMAS - fotos.len() {
                return Err(invalido());
            }
            for (j, f) in grupo.iter().enumerate() {
                fotos.push(dibujo(f, d, &mut restantes)?);
                marcas.push(Marca {
                    pista: pista as u8,
                    unir: j != 0,
                    oculta: primera && !visible,
                    espacio: 0,
                });
                primera = false;
            }
        }
        if primera {
            return Err(invalido());
        }
    }
    Animacion::crear(fotos, numero(&raiz["fps"])?)
        .and_then(|a| a.con_marcas(marcas))
        .map_err(|_| invalido())
}
