//! @file indexed.rs
//! @brief Bloques inmutables e índice con dos ranuras de publicación.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Error, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::Path;

use tempfile::NamedTempFile;
use trazo_core::{
    Animacion, BYTES_BLOQUE, BloqueRaster, Capa, Capas, Compresor, Dimensiones, EntradaCapa,
    MAX_FOTOGRAMAS, Marca,
};

use super::{
    FIRMA, RESPALDO, abrir, codificar, decodificar, entero, invalido, leer, ruta_respaldo,
};
use crate::Lz4;

const INICIO: u32 = 48;
const MAX_INDICE: usize = 32 << 20;
const MAX_UNICOS: usize = 4096;
const MAX_REFERENCIAS: usize = 1_000_000;
const MAX_DISCO: u64 = 2 << 30;
const AUTO: [u8; 8] = *b"TRAZO\0\x07A";

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct Referencia {
    pos: u32,
    n: u32,
    crc: u32,
}

struct Indice {
    revision: u32,
    pos: u32,
    datos: Vec<u8>,
}

pub(super) fn firma(base: &[u8; 8]) -> [u8; 8] {
    let mut marca = *base;
    marca[6] = 7;
    marca
}

fn tomar<'a>(datos: &mut &'a [u8], n: usize) -> io::Result<&'a [u8]> {
    let (parte, resto) = datos.split_at_checked(n).ok_or_else(invalido)?;
    *datos = resto;
    Ok(parte)
}

fn leer_en(f: &mut File, pos: u32, n: usize) -> io::Result<Vec<u8>> {
    f.seek(SeekFrom::Start(u64::from(pos)))?;
    let mut datos = Vec::new();
    datos.try_reserve_exact(n).map_err(Error::other)?;
    datos.resize(n, 0);
    f.read_exact(&mut datos)?;
    Ok(datos)
}

fn indice(f: &mut File) -> io::Result<Indice> {
    let limite = f.metadata()?.len();
    if limite > MAX_DISCO {
        return Err(invalido());
    }
    let mut mejor = None;
    for ranura in leer_en(f, 8, 40)?.as_chunks::<20>().0 {
        let mut r = ranura.as_slice();
        let revision = entero(&mut r)?;
        let pos = entero(&mut r)?;
        let n = entero(&mut r)?;
        let crc = entero(&mut r)?;
        if crc32fast::hash(&ranura[..16]) != entero(&mut r)? || revision == 0 {
            continue;
        }
        if mejor
            .as_ref()
            .is_none_or(|i: &(u32, u32, u32, u32)| i.0 < revision)
        {
            mejor = Some((revision, pos, n, crc))
        }
    }
    let (revision, pos, n, crc) = mejor.ok_or_else(invalido)?;
    if pos < INICIO || n as usize > MAX_INDICE || u64::from(pos) + u64::from(n) > limite {
        return Err(invalido());
    }
    let datos = leer_en(f, pos, n as usize)?;
    if crc32fast::hash(&datos) != crc {
        return Err(invalido());
    }
    Ok(Indice {
        revision,
        pos,
        datos,
    })
}

fn bloque(f: &mut File, r: Referencia) -> io::Result<Vec<u8>> {
    let bytes = leer_en(f, r.pos, r.n as usize)?;
    let datos = if bytes.len() == BYTES_BLOQUE {
        bytes
    } else {
        let mut salida = vec![0; BYTES_BLOQUE];
        Lz4.descomprimir(&bytes, &mut salida)
            .map_err(|_| invalido())?;
        salida
    };
    if crc32fast::hash(&datos) != r.crc {
        return Err(invalido());
    }
    Ok(datos)
}

fn reconstruir(
    f: &mut File,
    indice: &Indice,
    d: Dimensiones,
    solo: Option<usize>,
    mut catalogo: Option<&mut HashMap<u32, Referencia>>,
) -> io::Result<Animacion> {
    let mut datos = indice.datos.as_slice();
    if entero(&mut datos)? != d.ancho_px() || entero(&mut datos)? != d.alto_px() {
        return Err(invalido());
    }
    let fps = entero(&mut datos)?;
    let cantidad = entero(&mut datos)? as usize;
    if !(1..=MAX_FOTOGRAMAS).contains(&cantidad)
        || solo.is_some_and(|i| i >= cantidad)
        || !(1..=120).contains(&fps)
    {
        return Err(invalido());
    }
    let mut cache = HashMap::new();
    let mut fotos = Vec::new();
    let mut marcas = Vec::new();
    let mut restantes = MAX_REFERENCIAS;
    let mut anterior = None;
    for i in 0..cantidad {
        let [pista, estado, a, b] = entero(&mut datos)?.to_le_bytes();
        if estado > 3 {
            return Err(invalido());
        }
        let largo = entero(&mut datos)? as usize;
        let (cuerpo, n, mut refs) = if largo == 0 {
            anterior.ok_or_else(invalido)?
        } else {
            let cuerpo = tomar(&mut datos, largo)?;
            let n = entero(&mut datos)? as usize;
            let refs = tomar(&mut datos, n.checked_mul(24).ok_or_else(invalido)?)?;
            anterior = Some((cuerpo, n, refs));
            (cuerpo, n, refs)
        };
        restantes = restantes.checked_sub(n).ok_or_else(invalido)?;
        if solo.is_some_and(|j| j != i) {
            continue;
        }
        let base = decodificar(cuerpo, d, FIRMA)?;
        let mut lista = base.lista().to_vec();
        if lista.iter().any(|c| c.pixeles.contar_bloques() != 0) {
            return Err(invalido());
        }
        for _ in 0..n {
            let capa = lista
                .get_mut(entero(&mut refs)? as usize)
                .ok_or_else(invalido)?;
            let x = entero(&mut refs)?;
            let y = entero(&mut refs)?;
            let r = Referencia {
                pos: entero(&mut refs)?,
                n: entero(&mut refs)?,
                crc: entero(&mut refs)?,
            };
            if r.pos < INICIO
                || r.n == 0
                || r.n as usize > BYTES_BLOQUE
                || r.pos.checked_add(r.n).is_none_or(|fin| fin > indice.pos)
            {
                return Err(invalido());
            }
            let lleno = cache.len() >= MAX_UNICOS;
            if let std::collections::hash_map::Entry::Vacant(v) = cache.entry(r) {
                if lleno {
                    return Err(invalido());
                }
                let bytes = bloque(f, r)?;
                v.insert(
                    BloqueRaster::crear(bytes.as_chunks::<4>().0.to_vec())
                        .map_err(|_| invalido())?,
                );
                if let Some(mapa) = catalogo.as_mut() {
                    mapa.insert(r.crc, r);
                }
            }
            capa.pixeles
                .enlazar(x, y, &cache[&r])
                .map_err(|_| invalido())?;
        }
        fotos.push(Capas::reconstruir(lista, base.activa().id).map_err(|_| invalido())?);
        marcas.push(Marca {
            pista,
            unir: estado & 1 != 0,
            oculta: estado & 2 != 0,
            espacio: u16::from_le_bytes([a, b]),
        });
    }
    if !datos.is_empty() {
        return Err(invalido());
    }
    let animacion = Animacion::crear(fotos, fps).map_err(|_| invalido())?;
    if solo.is_some() {
        Ok(animacion)
    } else {
        animacion.con_marcas(marcas).map_err(|_| invalido())
    }
}

pub(super) fn leer_actual(
    f: &mut File,
    d: Dimensiones,
    solo: Option<usize>,
) -> io::Result<Animacion> {
    let actual = indice(f)?;
    reconstruir(f, &actual, d, solo, None)
}

/// @brief Abre una pila por índice de archivo sin decodificar otros dibujos del formato 7.
pub fn abrir_fotograma(ruta: &Path, d: Dimensiones, i: usize) -> io::Result<Capas> {
    if !fs::symlink_metadata(ruta)?.is_file() {
        return Err(invalido());
    }
    let mut f = File::open(ruta)?;
    if leer_en(&mut f, 0, 8)? != firma(FIRMA) {
        return Err(invalido());
    }
    Ok(leer_actual(&mut f, d, Some(i))?.fotogramas()[0].clone())
}

fn anexar(f: &mut File, datos: &[u8]) -> io::Result<u32> {
    let pos = f.seek(SeekFrom::End(0))?;
    if pos + datos.len() as u64 > MAX_DISCO {
        return Err(invalido());
    }
    f.write_all(datos)?;
    u32::try_from(pos).map_err(Error::other)
}

fn guardar_bloque(
    f: &mut File,
    bytes: &[u8],
    anteriores: &HashMap<u32, Referencia>,
) -> io::Result<Referencia> {
    let crc = crc32fast::hash(bytes);
    if let Some(&r) = anteriores.get(&crc)
        && bloque(f, r)? == bytes
    {
        return Ok(r);
    }
    let comprimido = Lz4.comprimir(bytes).map_err(Error::other)?;
    let datos = comprimido.as_deref().unwrap_or(bytes);
    Ok(Referencia {
        pos: anexar(f, datos)?,
        n: datos.len() as u32,
        crc,
    })
}

fn escribir(
    f: &mut File,
    a: &Animacion,
    revision: u32,
    anteriores: &HashMap<u32, Referencia>,
    publicar: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let longitud = f.metadata()?.len();
    let d = a.dimensiones();
    let mut datos = Vec::new();
    let mut usados = HashMap::new();
    let mut restantes = MAX_REFERENCIAS;
    for valor in [
        d.ancho_px(),
        d.alto_px(),
        a.fps(),
        a.fotogramas().len() as u32,
    ] {
        datos.extend(valor.to_le_bytes());
    }
    let mut anterior = None;
    for (foto, m) in a.fotogramas().iter().zip(a.marcas()) {
        if datos.len() + 8 > MAX_INDICE {
            return Err(invalido());
        }
        datos.extend([m.pista, u8::from(m.unir) | u8::from(m.oculta) << 1]);
        datos.extend(m.espacio.to_le_bytes());
        let n: usize = foto
            .lista()
            .iter()
            .map(|c| c.pixeles.contar_bloques())
            .sum();
        restantes = restantes.checked_sub(n).ok_or_else(invalido)?;
        if anterior == Some(foto) {
            datos.extend(0u32.to_le_bytes());
            continue;
        }
        anterior = Some(foto);
        let mut lista = Vec::new();

        for entrada in foto.lista() {
            lista.push(EntradaCapa {
                pixeles: Capa::crear(d),
                ..entrada.clone()
            });
        }
        let base = Capas::reconstruir(lista, foto.activa().id).map_err(Error::other)?;
        let cuerpo = codificar(&base, FIRMA)?;
        let extra = 8 + cuerpo.len() + n * 24;
        if datos.len() + extra > MAX_INDICE {
            return Err(invalido());
        }
        datos.try_reserve(extra).map_err(Error::other)?;
        datos.extend((cuerpo.len() as u32).to_le_bytes());
        datos.extend(cuerpo);
        datos.extend((n as u32).to_le_bytes());
        for (i, capa) in foto.lista().iter().enumerate() {
            for ((x, y), p) in capa.pixeles.bloques() {
                let bytes = p.as_flattened();
                let lleno = usados.len() >= MAX_UNICOS;
                let r = match usados.entry(bytes) {
                    std::collections::hash_map::Entry::Occupied(e) => *e.get(),
                    std::collections::hash_map::Entry::Vacant(e) => {
                        if lleno {
                            return Err(Error::other("Se superó el presupuesto de bloques únicos"));
                        }
                        *e.insert(guardar_bloque(f, bytes, anteriores)?)
                    }
                };
                for valor in [i as u32, x, y, r.pos, r.n, r.crc] {
                    datos.extend(valor.to_le_bytes());
                }
            }
        }
    }
    let pos = anexar(f, &datos)?;
    f.sync_all()?;
    let n = datos.len();
    let crc = crc32fast::hash(&datos);
    let recuperado = leer_en(f, pos, n)?;
    if datos != recuperado
        || reconstruir(
            f,
            &Indice {
                revision,
                pos,
                datos: recuperado,
            },
            d,
            None,
            None,
        )? != *a
    {
        return Err(invalido());
    }
    if let Err(error) = publicar() {
        f.set_len(longitud)?;
        f.sync_all()?;
        return Err(error);
    }
    let mut ranura = Vec::new();
    for valor in [revision, pos, n as u32, crc] {
        ranura.extend(valor.to_le_bytes());
    }
    ranura.extend(crc32fast::hash(&ranura).to_le_bytes());
    f.seek(SeekFrom::Start(8 + 20 * u64::from(revision % 2)))?;
    f.write_all(&ranura)?;
    f.sync_all()
}

fn temporal(dir: &Path, a: &Animacion, marca: [u8; 8]) -> io::Result<NamedTempFile> {
    let mut t = NamedTempFile::new_in(dir)?;
    t.write_all(&marca)?;
    t.write_all(&[0; 40])?;
    escribir(t.as_file_mut(), a, 1, &HashMap::new(), || Ok(()))?;
    if indice(t.as_file_mut())?.revision != 1 {
        return Err(invalido());
    }
    Ok(t)
}

fn directorio(ruta: &Path) -> &Path {
    ruta.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn sincronizar(_ruta: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(directorio(_ruta))?.sync_all()?;
    Ok(())
}

/// @brief Guarda una revisión con bloques compartidos y respaldo independiente.
pub fn guardar_incremental(
    ruta: &Path,
    a: &Animacion,
    anterior: Option<&Animacion>,
    cancelado: impl FnOnce() -> bool,
) -> io::Result<()> {
    if ruta.extension().is_none_or(|e| e != "trazo") {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "Usa la extensión .trazo",
        ));
    }
    let dir = directorio(ruta);
    let confirmar = || {
        if cancelado() {
            Err(Error::new(ErrorKind::Interrupted, "Guardado cancelado"))
        } else {
            Ok(())
        }
    };
    if let Some(base) = anterior {
        if !fs::symlink_metadata(ruta)?.is_file() {
            return Err(invalido());
        }
        #[cfg(windows)]
        let _reserva = super::reservar_escritura(ruta)?;
        let mut f = File::options().read(true).write(true).open(ruta)?;
        f.try_lock().map_err(Error::other)?;
        let mut refs = HashMap::new();
        let previo = if leer_en(&mut f, 0, 8)? == firma(FIRMA) {
            Some(indice(&mut f)?)
        } else {
            None
        };
        let actual = if let Some(i) = &previo {
            reconstruir(&mut f, i, a.dimensiones(), None, Some(&mut refs))?
        } else {
            f.rewind()?;
            leer(&mut f, a.dimensiones(), FIRMA)?
        };
        if actual != *base {
            return Err(Error::new(
                ErrorKind::AlreadyExists,
                "El archivo cambió en disco",
            ));
        }
        drop(actual);
        if base == a {
            return Ok(());
        }
        let respaldo = ruta_respaldo(ruta);
        let existe = respaldo.try_exists()?;
        if existe {
            abrir(&respaldo, a.dimensiones(), RESPALDO)?;
        }
        let copia = temporal(dir, base, firma(RESPALDO))?;
        let publicar = || {
            confirmar()?;
            if existe {
                copia.persist(respaldo)?;
            } else {
                copia.persist_noclobber(respaldo)?;
            }
            sincronizar(ruta)
        };
        if let Some(i) = previo {
            escribir(
                &mut f,
                a,
                i.revision.checked_add(1).ok_or_else(invalido)?,
                &refs,
                publicar,
            )?;
        } else {
            let nuevo = temporal(dir, a, firma(FIRMA))?;
            publicar()?;
            #[cfg(windows)]
            drop(f);
            nuevo.persist(ruta)?;
        }
    } else {
        let nuevo = temporal(dir, a, firma(FIRMA))?;
        confirmar()?;
        nuevo.persist_noclobber(ruta)?;
    }
    sincronizar(ruta)
}

/// @brief Escribe una instantánea de recuperación separada del proyecto.
pub fn autoguardar(ruta: &Path, a: &Animacion, anterior: Option<&Animacion>) -> io::Result<()> {
    let destino = ruta.with_extension("trazo.auto");
    let existe = destino.try_exists()?;
    if existe && anterior != Some(&recuperar_autoguardado(ruta, a.dimensiones())?) {
        return Err(Error::new(
            ErrorKind::AlreadyExists,
            "Ya existe una recuperación. Ábrela antes de reemplazarla",
        ));
    }
    let t = temporal(directorio(ruta), a, AUTO)?;
    if existe {
        t.persist(destino)?;
    } else {
        t.persist_noclobber(destino)?;
    }
    sincronizar(ruta)
}

/// @brief Recupera el último autoguardado sin tocar el original.
pub fn recuperar_autoguardado(ruta: &Path, d: Dimensiones) -> io::Result<Animacion> {
    abrir(&ruta.with_extension("trazo.auto"), d, &AUTO)
}
