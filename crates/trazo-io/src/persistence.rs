//! @file persistence.rs
//! @brief Persistencia transaccional y recuperación de proyectos .trazo.

mod indexed;
mod legacy;
pub use indexed::{abrir_fotograma, autoguardar, guardar_incremental, recuperar_autoguardado};
pub use legacy::importar_legacy;
use std::fs::{self, File};
use std::io::{self, Error, ErrorKind, Read, Seek, Write};
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;
use trazo_core::{
    Animacion, BYTES_BLOQUE, Capa, Capas, Deformacion, Dimensiones, EntradaCapa, Exposicion,
    FPS_INICIALES, IdCapa, IdCarpeta, LADO_BLOQUE_PX, MAX_CAPAS, MAX_FOTOGRAMAS, Marca, ModoMezcla,
    TipoDeformacion,
};

const FIRMA: &[u8; 8] = b"TRAZO\0\x01\0";
const RESPALDO: &[u8; 8] = b"TRAZO\0\x01B";
const CABECERA: usize = 20;
const REGISTRO: usize = 8 + BYTES_BLOQUE;
const MAX_BLOQUES: usize = 256;
const FIJOS_PROYECTO: usize = 8 + 4 + 4 + 4;
const FIJOS_CAPA: usize = 4 + 2 + 4 + CABECERA + 4;
const FIJOS_CAPA_V3: usize = FIJOS_CAPA + 15;
const POSES: &[u8; 8] = b"TRAZO\0\x06\0";
const COPIA_POSES: &[u8; 8] = b"TRAZO\0\x06B";
const CAPAS_PROTEGIDAS: &[u8; 8] = b"TRAZO\0\x08\0";
const COPIA_PROTEGIDA: &[u8; 8] = b"TRAZO\0\x08B";
const CAMINOS: &[u8; 8] = b"TRAZO\0\x09\0";
const COPIA_CAMINOS: &[u8; 8] = b"TRAZO\0\x09B";
const CAMINOS_LIBRES: &[u8; 8] = b"TRAZO\0\x0a\0";
const COPIA_LIBRE: &[u8; 8] = b"TRAZO\0\x0aB";
const MAX_RUTA_BYTES: usize = 2 + trazo_core::MAX_VERTICES_CAMINO * 4;
const FIJOS_CAPA_V6: usize = FIJOS_CAPA_V3 + 3 + 169 * 4;
const MAX_BYTES: usize =
    FIJOS_PROYECTO + MAX_CAPAS * (FIJOS_CAPA_V6 + 10 + MAX_RUTA_BYTES) + MAX_BLOQUES * REGISTRO;
const MULTICAPA: &[u8; 8] = b"TRAZO\0\x02\0";
const COPIA: &[u8; 8] = b"TRAZO\0\x02B";
const AVANZADO: &[u8; 8] = b"TRAZO\0\x03\0";
const COPIA_AVANZADA: &[u8; 8] = b"TRAZO\0\x03B";

const SECUENCIA: &[u8; 8] = b"TRAZO\0\x04\0";
const COPIA_SECUENCIA: &[u8; 8] = b"TRAZO\0\x04B";
const PISTAS: &[u8; 8] = b"TRAZO\0\x05\0";
const COPIA_PISTAS: &[u8; 8] = b"TRAZO\0\x05B";
const MAX_ARCHIVO: usize = 64 * 1024 * 1024;

/// @brief Construye un error de E/S estándar para archivos incompatibles o dañados.
/// @return `io::Error` de tipo `InvalidData`.
fn invalido() -> Error {
    Error::new(ErrorKind::InvalidData, "Proyecto incompatible o dañado")
}

/// @brief Codifica una capa individual en formato 1 con cabecera, índice y CRC32.
/// @param capa Capa fuente.
/// @param firma Firma de 8 bytes (principal o respaldo).
/// @return Flujo binario listo para escribir o error de límite/memoria.
fn codificar_capa(capa: &Capa, firma: &[u8; 8]) -> io::Result<Vec<u8>> {
    let cantidad = capa.contar_bloques();
    if cantidad > MAX_BLOQUES {
        return Err(invalido());
    }
    let mut datos = Vec::new();
    datos
        .try_reserve_exact(CABECERA + cantidad * REGISTRO + 4)
        .map_err(Error::other)?;
    datos.extend(firma);
    datos.extend(capa.dimensiones().ancho_px().to_le_bytes());
    datos.extend(capa.dimensiones().alto_px().to_le_bytes());
    datos.extend(u32::try_from(cantidad).map_err(Error::other)?.to_le_bytes());
    let mut bloques: Vec<_> = capa.bloques().collect();
    bloques.sort_unstable_by_key(|b| b.0);
    for ((x, y), _) in &bloques {
        datos.extend(x.to_le_bytes());
        datos.extend(y.to_le_bytes());
    }
    for (_, pixeles) in bloques {
        datos.extend_from_slice(pixeles.as_flattened());
    }
    datos.extend(crc32fast::hash(&datos).to_le_bytes());
    Ok(datos)
}

/// @brief Lee un entero `u32` little-endian avanzando el cursor de entrada.
/// @param datos Porción restante del flujo binario.
/// @return Entero decodificado o `InvalidData` si faltan bytes.
fn entero(datos: &mut &[u8]) -> io::Result<u32> {
    let (bytes, resto) = datos.split_first_chunk::<4>().ok_or_else(invalido)?;
    *datos = resto;
    Ok(u32::from_le_bytes(*bytes))
}

fn bytes_camino_libre(capa: &EntradaCapa) -> usize {
    match capa.movimiento.as_ref().map(|m| m.datos().2) {
        Some(trazo_core::Camino::Libre(ruta)) => 2 + ruta.puntos().len() * 4,
        _ => 0,
    }
}

/// @brief Codifica una colección de capas en formato 1, 2, 3 o 6.
/// @param capas Pila de capas del fotograma.
/// @param firma Firma base de formato 1; determina principal o respaldo en formatos 2, 3 y 6.
/// @return Flujo binario con CRC32 final o error de límite/memoria.
fn codificar(capas: &Capas, firma: &[u8; 8]) -> io::Result<Vec<u8>> {
    let lista = capas.lista();
    let activa = capas.activa();
    if lista.len() == 1
        && activa.id == IdCapa(1)
        && activa.visible
        && activa.opacidad == 255
        && activa.es_basica()
    {
        return codificar_capa(&activa.pixeles, firma);
    }
    let cantidad: usize = lista.iter().map(|c| c.pixeles.contar_bloques()).sum();
    if cantidad > MAX_BLOQUES {
        return Err(invalido());
    }
    let avanzado = lista.iter().any(|c| !c.es_basica());
    let bytes_libres: usize = lista.iter().map(bytes_camino_libre).sum();
    let caminos = lista.iter().any(|c| c.movimiento.is_some());
    let protegida = caminos || lista.iter().any(|c| c.bloqueada);
    let poses = protegida || lista.iter().any(|c| c.deformacion.is_some());
    let fijos = if poses {
        FIJOS_CAPA_V6 + if caminos { 10 } else { 0 }
    } else if avanzado {
        FIJOS_CAPA_V3
    } else {
        FIJOS_CAPA
    };
    let mut datos = Vec::new();
    datos
        .try_reserve_exact(
            FIJOS_PROYECTO + lista.len() * fijos + cantidad * REGISTRO + bytes_libres,
        )
        .map_err(Error::other)?;
    let marca = match (avanzado, firma == FIRMA) {
        (false, true) => MULTICAPA,
        (false, false) => COPIA,
        (true, true) if bytes_libres != 0 => CAMINOS_LIBRES,
        (true, false) if bytes_libres != 0 => COPIA_LIBRE,
        (true, true) if caminos => CAMINOS,
        (true, false) if caminos => COPIA_CAMINOS,
        (true, true) if protegida => CAPAS_PROTEGIDAS,
        (true, false) if protegida => COPIA_PROTEGIDA,
        (true, true) if poses => POSES,
        (true, false) if poses => COPIA_POSES,
        (true, true) => AVANZADO,
        (true, false) => COPIA_AVANZADA,
    };
    datos.extend(marca);
    datos.extend(
        u32::try_from(lista.len())
            .map_err(Error::other)?
            .to_le_bytes(),
    );
    datos.extend(activa.id.0.to_le_bytes());
    for entrada in lista {
        let cuerpo = codificar_capa(&entrada.pixeles, FIRMA)?;
        datos.extend(entrada.id.0.to_le_bytes());
        datos.extend([u8::from(entrada.visible), entrada.opacidad]);
        if avanzado {
            datos.extend([
                entrada.modo.codigo(),
                u8::from(entrada.recortar) | (u8::from(entrada.bloqueada) << 1),
            ]);
            datos.extend(entrada.carpeta.map_or(0u32, |c| c.0).to_le_bytes());
            if let Some(exp) = entrada.exposicion {
                datos.push(1);
                datos.extend(exp.inicio().to_le_bytes());
                datos.extend(exp.fin().to_le_bytes());
            } else {
                datos.push(0);
            }
        }
        if poses {
            if let Some(p) = &entrada.deformacion {
                match p.tipo() {
                    TipoDeformacion::Malla {
                        columnas,
                        filas,
                        bicubica,
                    } => datos.extend([1 + u8::from(bicubica), columnas, filas]),
                    TipoDeformacion::Curva { radio } => {
                        datos.push(3);
                        datos.extend(radio.to_le_bytes());
                    }
                }
                for valor in p.cambios().as_flattened() {
                    datos.extend(valor.to_le_bytes());
                }
            } else {
                datos.push(0);
            }
        }
        if caminos {
            if let Some(m) = &entrada.movimiento {
                let (inicio, fin, camino, ritmo) = m.datos();
                let (forma, delta) = match camino {
                    trazo_core::Camino::Recta(d) => (1, *d),
                    trazo_core::Camino::Circulo(r) => (2, [*r, 0]),
                    trazo_core::Camino::Cuadro(d) => (3, *d),
                    trazo_core::Camino::Libre(_) => (4, [0, 0]),
                };
                let ritmo = match ritmo {
                    trazo_core::Interpolacion::Lineal => 0,
                    trazo_core::Interpolacion::Suave => 1,
                    trazo_core::Interpolacion::Acelerar => 2,
                    trazo_core::Interpolacion::Frenar => 3,
                    _ => return Err(invalido()),
                };
                datos.extend([forma, ritmo]);
                datos.extend(inicio.to_le_bytes());
                datos.extend(fin.to_le_bytes());
                if let trazo_core::Camino::Libre(ruta) = camino {
                    datos.extend((ruta.puntos().len() as u16).to_le_bytes());
                    for punto in ruta.puntos() {
                        for d in punto {
                            datos.extend(d.to_le_bytes());
                        }
                    }
                } else {
                    for d in delta {
                        datos.extend(d.to_le_bytes());
                    }
                }
            } else {
                datos.push(0);
            }
        }
        datos.extend(
            u32::try_from(cuerpo.len())
                .map_err(Error::other)?
                .to_le_bytes(),
        );
        datos.extend_from_slice(&cuerpo);
    }
    datos.extend(crc32fast::hash(&datos).to_le_bytes());
    Ok(datos)
}

/// @brief Lee y valida un archivo de proyecto abierto.
/// @param archivo Descriptor abierto en el inicio del archivo.
/// @param dimensiones Dimensiones esperadas del lienzo.
/// @param firma Firma esperada para formato 1 (principal o respaldo).
/// @return Pila de capas reconstruida o error de integridad/E/S.
fn leer(archivo: &mut File, dimensiones: Dimensiones, firma: &[u8; 8]) -> io::Result<Animacion> {
    let mut marca = [0; 8];
    archivo.read_exact(&mut marca)?;
    archivo.rewind()?;
    if marca == indexed::firma(firma) {
        return indexed::leer_actual(archivo, dimensiones, None);
    }
    if firma != FIRMA && firma != RESPALDO {
        return Err(invalido());
    }
    let longitud = usize::try_from(archivo.metadata()?.len()).map_err(|_| invalido())?;
    if !(CABECERA + 4..=MAX_ARCHIVO).contains(&longitud) {
        return Err(invalido());
    }
    let mut contenido = Vec::new();
    contenido
        .try_reserve_exact(longitud)
        .map_err(Error::other)?;
    contenido.resize(longitud, 0);
    archivo.read_exact(&mut contenido)?;
    if archivo.read(&mut [0])? != 0 {
        return Err(invalido());
    }
    let marca = if firma == FIRMA {
        SECUENCIA
    } else {
        COPIA_SECUENCIA
    };
    let firma_pistas = if firma == FIRMA { PISTAS } else { COPIA_PISTAS };
    let multiple = contenido.starts_with(firma_pistas);
    let marca = if multiple { firma_pistas } else { marca };
    if !contenido.starts_with(marca) {
        return decodificar(&contenido, dimensiones, firma).map(Animacion::from);
    }
    let mut datos = validar(&contenido, marca)?;
    let fps = entero(&mut datos)?;
    let cantidad = usize::try_from(entero(&mut datos)?).map_err(|_| invalido())?;
    if !(1..=MAX_FOTOGRAMAS).contains(&cantidad) || !(1..=120).contains(&fps) {
        return Err(invalido());
    }
    let mut marcas = Vec::with_capacity(cantidad);
    let mut lista: Vec<Capas> = Vec::with_capacity(cantidad);
    for _ in 0..cantidad {
        if multiple {
            let [pista, estado, a, b] = entero(&mut datos)?.to_le_bytes();
            if estado > 3 {
                return Err(invalido());
            }
            marcas.push(Marca {
                pista,
                unir: estado & 1 != 0,
                oculta: estado & 2 != 0,
                espacio: u16::from_le_bytes([a, b]),
            });
        }
        let n = usize::try_from(entero(&mut datos)?).map_err(|_| invalido())?;
        let (cuerpo, resto) = datos.split_at_checked(n).ok_or_else(invalido)?;
        datos = resto;
        let capas = if n == 0 {
            lista.last().ok_or_else(invalido)?.clone()
        } else {
            decodificar(cuerpo, dimensiones, FIRMA)?
        };
        lista.push(capas);
    }
    if !datos.is_empty() {
        return Err(invalido());
    }
    let animacion = Animacion::crear(lista, fps).map_err(|_| invalido())?;
    if multiple {
        animacion.con_marcas(marcas).map_err(|_| invalido())
    } else {
        Ok(animacion)
    }
}

fn leer_pose(datos: &mut &[u8], d: Dimensiones) -> io::Result<Option<Deformacion>> {
    let (&codigo, resto) = datos.split_first().ok_or_else(invalido)?;
    *datos = resto;
    if codigo == 0 {
        return Ok(None);
    }
    let (&[a, b], resto) = datos.split_first_chunk().ok_or_else(invalido)?;
    *datos = resto;
    let tipo = match codigo {
        1 | 2 => TipoDeformacion::Malla {
            columnas: a,
            filas: b,
            bicubica: codigo == 2,
        },
        3 => TipoDeformacion::Curva {
            radio: u16::from_le_bytes([a, b]),
        },
        _ => return Err(invalido()),
    };
    let cantidad = tipo.cantidad().map_err(|_| invalido())?;
    let mut cambios = Vec::with_capacity(cantidad);
    for _ in 0..cantidad {
        let (&[a, b, c, e], resto) = datos.split_first_chunk().ok_or_else(invalido)?;
        *datos = resto;
        cambios.push([i16::from_le_bytes([a, b]), i16::from_le_bytes([c, e])]);
    }
    Deformacion::reconstruir(d, tipo, cambios)
        .map(Some)
        .map_err(|_| invalido())
}

/// @brief Decodifica exactamente un fotograma sin permitir secuencias anidadas.
fn leer_movimiento(datos: &mut &[u8], libres: bool) -> io::Result<Option<trazo_core::Movimiento>> {
    let (&forma, resto) = datos.split_first().ok_or_else(invalido)?;
    *datos = resto;
    if forma == 0 {
        return Ok(None);
    }
    let (&[ritmo, a, b, c, d], resto) = datos.split_first_chunk().ok_or_else(invalido)?;
    *datos = resto;
    let camino = if forma == 4 && libres {
        let (&cantidad, resto) = datos.split_first_chunk::<2>().ok_or_else(invalido)?;
        let n = usize::from(u16::from_le_bytes(cantidad));
        if !(2..=trazo_core::MAX_VERTICES_CAMINO).contains(&n) {
            return Err(invalido());
        }
        let (cuerpo, resto) = resto.split_at_checked(n * 4).ok_or_else(invalido)?;
        let mut puntos = [[0; 2]; trazo_core::MAX_VERTICES_CAMINO];
        for (p, &[x, y, u, v]) in puntos.iter_mut().zip(cuerpo.as_chunks::<4>().0) {
            *p = [i16::from_le_bytes([x, y]), i16::from_le_bytes([u, v])];
        }
        *datos = resto;
        trazo_core::Camino::Libre(
            trazo_core::RutaLibre::crear(&puntos[..n]).map_err(|_| invalido())?,
        )
    } else {
        let (&[x, y, u, v], resto) = datos.split_first_chunk().ok_or_else(invalido)?;
        *datos = resto;
        let delta = [i16::from_le_bytes([x, y]), i16::from_le_bytes([u, v])];
        match forma {
            1 => trazo_core::Camino::Recta(delta),
            2 if delta[1] == 0 => trazo_core::Camino::Circulo(delta[0]),
            3 => trazo_core::Camino::Cuadro(delta),
            _ => return Err(invalido()),
        }
    };
    let ritmo = match ritmo {
        0 => trazo_core::Interpolacion::Lineal,
        1 => trazo_core::Interpolacion::Suave,
        2 => trazo_core::Interpolacion::Acelerar,
        3 => trazo_core::Interpolacion::Frenar,
        _ => return Err(invalido()),
    };
    trazo_core::Movimiento::crear(
        u16::from_le_bytes([a, b]),
        u16::from_le_bytes([c, d]),
        camino,
        ritmo,
    )
    .map(Some)
    .map_err(|_| invalido())
}

fn decodificar(contenido: &[u8], dimensiones: Dimensiones, firma: &[u8; 8]) -> io::Result<Capas> {
    if contenido.len() > MAX_BYTES {
        return Err(invalido());
    }
    if contenido.starts_with(firma) {
        return decodificar_capa(contenido, dimensiones, firma).map(Capas::inicial);
    }
    let marca_v2 = if firma == FIRMA { MULTICAPA } else { COPIA };
    let marca_v3 = if firma == FIRMA {
        AVANZADO
    } else {
        COPIA_AVANZADA
    };
    let marca_v6 = if firma == FIRMA { POSES } else { COPIA_POSES };
    let marca_v8 = if firma == FIRMA {
        CAPAS_PROTEGIDAS
    } else {
        COPIA_PROTEGIDA
    };
    let marca_v9 = if firma == FIRMA {
        CAMINOS
    } else {
        COPIA_CAMINOS
    };
    let marca_v10 = if firma == FIRMA {
        CAMINOS_LIBRES
    } else {
        COPIA_LIBRE
    };
    let libres = contenido.starts_with(marca_v10);
    let caminos = libres || contenido.starts_with(marca_v9);
    let protegida = caminos || contenido.starts_with(marca_v8);
    let poses = protegida || contenido.starts_with(marca_v6);
    let (avanzado, mut datos) = if libres {
        (true, validar(contenido, marca_v10)?)
    } else if caminos {
        (true, validar(contenido, marca_v9)?)
    } else if protegida {
        (true, validar(contenido, marca_v8)?)
    } else if poses {
        (true, validar(contenido, marca_v6)?)
    } else if contenido.starts_with(marca_v3) {
        (true, validar(contenido, marca_v3)?)
    } else {
        (false, validar(contenido, marca_v2)?)
    };
    let cantidad = usize::try_from(entero(&mut datos)?).map_err(Error::other)?;
    if !(1..=MAX_CAPAS).contains(&cantidad) {
        return Err(invalido());
    }
    let activa = IdCapa(entero(&mut datos)?);
    let mut lista = Vec::with_capacity(cantidad);
    let mut total = 0;
    for _ in 0..cantidad {
        let id = IdCapa(entero(&mut datos)?);
        let (&[visible, opacidad], resto) = datos.split_first_chunk::<2>().ok_or_else(invalido)?;
        if visible > 1 {
            return Err(invalido());
        }
        datos = resto;
        let (modo, recortar, bloqueada, carpeta, exposicion) = if avanzado {
            let (&[codigo_modo, rec], resto) =
                datos.split_first_chunk::<2>().ok_or_else(invalido)?;
            let maximo = if protegida { 3 } else { 1 };
            if rec > maximo {
                return Err(invalido());
            }
            let modo = ModoMezcla::desde_codigo(codigo_modo).ok_or_else(invalido)?;
            datos = resto;
            let raw_carpeta = entero(&mut datos)?;
            let carpeta = (raw_carpeta != 0).then_some(IdCarpeta(raw_carpeta));
            let (&tiene_exp, resto) = datos.split_first().ok_or_else(invalido)?;
            datos = resto;
            let exposicion = match tiene_exp {
                0 => None,
                1 => {
                    let inicio = entero(&mut datos)?;
                    let fin = entero(&mut datos)?;
                    Some(Exposicion::crear(inicio, fin).map_err(|_| invalido())?)
                }
                _ => return Err(invalido()),
            };
            (modo, rec & 1 != 0, rec & 2 != 0, carpeta, exposicion)
        } else {
            (ModoMezcla::Normal, false, false, None, None)
        };
        let deformacion = if poses {
            leer_pose(&mut datos, dimensiones)?
        } else {
            None
        };
        let movimiento = if caminos {
            leer_movimiento(&mut datos, libres)?
        } else {
            None
        };
        let longitud = usize::try_from(entero(&mut datos)?).map_err(Error::other)?;
        let (cuerpo, resto) = datos.split_at_checked(longitud).ok_or_else(invalido)?;
        datos = resto;
        let pixeles = decodificar_capa(cuerpo, dimensiones, FIRMA)?;
        total += pixeles.contar_bloques();
        if total > MAX_BLOQUES {
            return Err(invalido());
        }
        lista.push(EntradaCapa {
            id,
            visible: visible == 1,
            opacidad,
            modo,
            recortar,
            bloqueada,
            carpeta,
            exposicion,
            deformacion,
            movimiento,
            pixeles,
        });
    }
    if !datos.is_empty() {
        return Err(invalido());
    }
    Capas::reconstruir(lista, activa).map_err(|_| invalido())
}

/// @brief Verifica el CRC32 final y la firma de cabecera de un flujo binario.
/// @param contenido Bytes completos del archivo o bloque.
/// @param firma Firma esperada de 8 bytes.
/// @return Carga útil sin firma ni suma de comprobación, o `InvalidData`.
fn validar<'a>(contenido: &'a [u8], firma: &[u8; 8]) -> io::Result<&'a [u8]> {
    let (datos, suma) = contenido.split_last_chunk::<4>().ok_or_else(invalido)?;
    if crc32fast::hash(datos) != u32::from_le_bytes(*suma) {
        return Err(invalido());
    }
    datos.strip_prefix(firma).ok_or_else(invalido)
}

/// @brief Decodifica una capa en formato 1 validando orden de bloques y píxeles no vacíos.
/// @param contenido Bytes completos de la capa con firma y CRC32.
/// @param dimensiones Dimensiones esperadas.
/// @param firma Firma esperada de 8 bytes.
/// @return `Capa` reconstruida o `InvalidData`.
fn decodificar_capa(
    contenido: &[u8],
    dimensiones: Dimensiones,
    firma: &[u8; 8],
) -> io::Result<Capa> {
    let mut datos = validar(contenido, firma)?;
    if entero(&mut datos)? != dimensiones.ancho_px() || entero(&mut datos)? != dimensiones.alto_px()
    {
        return Err(invalido());
    }
    let cantidad = usize::try_from(entero(&mut datos)?).map_err(|_| invalido())?;
    if cantidad > MAX_BLOQUES || datos.len() != cantidad * REGISTRO {
        return Err(invalido());
    }
    let (mut indice, bloques) = datos.split_at(cantidad * 8);
    let mut capa = Capa::crear(dimensiones);
    let mut anterior = None;
    let lado = LADO_BLOQUE_PX;
    for bloque in bloques.as_chunks::<BYTES_BLOQUE>().0 {
        let x = entero(&mut indice)?;
        let y = entero(&mut indice)?;
        if x >= dimensiones.ancho_px().div_ceil(lado)
            || y >= dimensiones.alto_px().div_ceil(lado)
            || anterior.is_some_and(|clave| clave >= (x, y))
        {
            return Err(invalido());
        }
        anterior = Some((x, y));
        let mut ocupado = false;
        for (i, &pixel) in (0u32..).zip(bloque.as_chunks::<4>().0) {
            if pixel == [0; 4] {
                continue;
            }
            if pixel[3] == 0 {
                return Err(invalido());
            }
            capa.escribir_pixel(x * lado + i % lado, y * lado + i / lado, pixel)
                .map_err(Error::other)?;
            ocupado = true;
        }
        if !ocupado {
            return Err(invalido());
        }
    }
    Ok(capa)
}

/// @brief Calcula la ruta de respaldo `.trazo.bak` asociada a un proyecto.
/// @param ruta Ruta principal `.trazo`.
/// @return Ruta del archivo de respaldo.
fn ruta_respaldo(ruta: &Path) -> PathBuf {
    ruta.with_extension("trazo.bak")
}

/// @brief Abre un archivo regular (sin enlaces simbólicos) y valida su contenido.
/// @param ruta Ruta al archivo en disco.
/// @param dimensiones Dimensiones esperadas.
/// @param firma Firma esperada para formato 1.
/// @return Capas cargadas o error de E/S / integridad.
fn abrir(ruta: &Path, dimensiones: Dimensiones, firma: &[u8; 8]) -> io::Result<Animacion> {
    if !fs::symlink_metadata(ruta)?.is_file() {
        return Err(invalido());
    }
    leer(&mut File::open(ruta)?, dimensiones, firma)
}

/// @brief Abre un proyecto `.trazo` validando firma, dimensiones, CRC32 y muestras.
/// @param ruta Ruta del archivo `.trazo`.
/// @param dimensiones Dimensiones esperadas del lienzo.
/// @return `Capas` reconstruidas o error de E/S / formato.
pub fn abrir_animacion(ruta: &Path, dimensiones: Dimensiones) -> io::Result<Animacion> {
    abrir(ruta, dimensiones, FIRMA)
}

/// @brief Lee la versión anterior desde `.trazo.bak` sin modificar el archivo principal.
/// @param ruta Ruta del proyecto principal `.trazo`.
/// @param dimensiones Dimensiones esperadas del lienzo.
/// @return `Capas` del respaldo o error de E/S / formato.
pub fn recuperar_animacion(ruta: &Path, dimensiones: Dimensiones) -> io::Result<Animacion> {
    abrir(&ruta_respaldo(ruta), dimensiones, RESPALDO)
}

/// @brief Escribe, sincroniza y relee un archivo temporal en el mismo directorio.
/// @param directorio Directorio destino donde se creará el temporal.
/// @param capa Capas a serializar.
/// @param firma Firma de formato 1 (principal o respaldo).
/// @return Archivo temporal verificado o error de E/S / verificación.
fn preparar(directorio: &Path, capa: &Animacion, firma: &[u8; 8]) -> io::Result<NamedTempFile> {
    let mut temporal = NamedTempFile::new_in(directorio)?;
    let lista = capa.fotogramas();
    let multiple = capa.marcas().iter().any(|m| *m != Marca::default());
    if !multiple && lista.len() == 1 && capa.fps() == FPS_INICIALES {
        temporal.write_all(&codificar(&lista[0], firma)?)?;
    } else {
        let mut crc = crc32fast::Hasher::new();
        let mut total = 4usize;
        let mut escribir = |bytes: &[u8]| -> io::Result<()> {
            total = total.checked_add(bytes.len()).ok_or_else(invalido)?;
            if total > MAX_ARCHIVO {
                return Err(Error::new(
                    ErrorKind::InvalidInput,
                    "La animación supera 64 MiB",
                ));
            }
            crc.update(bytes);
            temporal.write_all(bytes)
        };
        escribir(if multiple {
            if firma == FIRMA { PISTAS } else { COPIA_PISTAS }
        } else if firma == FIRMA {
            SECUENCIA
        } else {
            COPIA_SECUENCIA
        })?;
        escribir(&capa.fps().to_le_bytes())?;
        escribir(
            &u32::try_from(lista.len())
                .map_err(Error::other)?
                .to_le_bytes(),
        )?;
        let mut anterior = None;
        for (capas, m) in lista.iter().zip(capa.marcas()) {
            if multiple {
                let [a, b] = m.espacio.to_le_bytes();
                escribir(&[m.pista, u8::from(m.unir) | u8::from(m.oculta) << 1, a, b])?;
            }
            if anterior == Some(capas) {
                escribir(&0u32.to_le_bytes())?;
            } else {
                let cuerpo = codificar(capas, FIRMA)?;
                escribir(
                    &u32::try_from(cuerpo.len())
                        .map_err(Error::other)?
                        .to_le_bytes(),
                )?;
                escribir(&cuerpo)?;
            }
            anterior = Some(capas);
        }
        temporal.write_all(&crc.finalize().to_le_bytes())?;
    }
    temporal.as_file().sync_all()?;
    temporal.rewind()?;
    if &leer(temporal.as_file_mut(), capa.dimensiones(), firma)? != capa {
        return Err(invalido());
    }
    Ok(temporal)
}

/// @brief Mantiene la exclusión al cerrar el original para sustituirlo en Windows.
#[cfg(windows)]
fn reservar_escritura(ruta: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;

    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    File::options()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(ruta.with_extension("trazo.lock"))
}

/// @brief Guarda capas de forma transaccional conservando la versión previa en `.trazo.bak`.
/// @param ruta Ruta destino con extensión `.trazo`.
/// @param capa Instantánea de capas a persistir.
/// @param anterior Versión previa esperada en disco; `None` exige archivo nuevo.
/// @param cancelado Predicado consultado justo antes de publicar el archivo temporal.
/// @return `Ok(())` al confirmar en disco o error recuperable de E/S / conflicto / cancelación.
pub fn guardar_animacion(
    ruta: &Path,
    capa: &Animacion,
    anterior: Option<&Animacion>,
    cancelado: impl FnOnce() -> bool,
) -> io::Result<()> {
    if ruta.extension().is_none_or(|e| e != "trazo") {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "Usa la extensión .trazo",
        ));
    }
    let grande = |a: &Animacion| {
        let mut total = 20usize;
        let mut anterior = None;
        a.fotogramas().iter().any(|foto| {
            if anterior == Some(foto) {
                total += 8;
                return total >= MAX_ARCHIVO;
            }
            anterior = Some(foto);
            let n: usize = foto
                .lista()
                .iter()
                .map(|c| c.pixeles.contar_bloques())
                .sum();
            total += n * REGISTRO
                + foto.lista().len() * (FIJOS_CAPA_V6 + 10)
                + foto.lista().iter().map(bytes_camino_libre).sum::<usize>()
                + FIJOS_PROYECTO
                + 12;
            n > MAX_BLOQUES || total >= MAX_ARCHIVO
        })
    };
    if grande(capa) || anterior.is_some_and(grande) {
        return guardar_incremental(ruta, capa, anterior, cancelado);
    }
    let directorio = ruta
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let temporal = preparar(directorio, capa, FIRMA)?;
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
        let _reserva = reservar_escritura(ruta)?;
        let mut original = File::options().read(true).write(true).open(ruta)?;
        original.try_lock().map_err(Error::other)?;
        if base.dimensiones() != capa.dimensiones()
            || &leer(&mut original, capa.dimensiones(), FIRMA)? != base
        {
            return Err(Error::new(
                ErrorKind::AlreadyExists,
                "El archivo cambió en disco. Guarda con otro nombre",
            ));
        }
        if base == capa {
            return Ok(());
        }
        let respaldo = ruta_respaldo(ruta);
        let copia = preparar(directorio, base, RESPALDO)?;
        let existe = respaldo.try_exists()?;
        if existe {
            recuperar_animacion(ruta, capa.dimensiones())?;
        }
        confirmar()?;
        if existe {
            copia.persist(respaldo)?;
        } else {
            copia.persist_noclobber(respaldo)?;
        }
        #[cfg(unix)]
        File::open(directorio)?.sync_all()?;
        #[cfg(windows)]
        drop(original);
        temporal.persist(ruta)?;
    } else {
        confirmar()?;
        temporal.persist_noclobber(ruta)?;
    }
    #[cfg(unix)]
    File::open(directorio)?.sync_all()?;
    Ok(())
}

fn fija(animacion: Animacion) -> io::Result<Capas> {
    if animacion.fotogramas().len() != 1
        || animacion.marcas()[0] != Marca::default()
        || animacion.fps() != FPS_INICIALES
    {
        return Err(invalido());
    }
    Ok(animacion.fotogramas()[0].clone())
}

/// @brief Abre una imagen fija sin descartar información temporal.
pub fn abrir_capas(ruta: &Path, dimensiones: Dimensiones) -> io::Result<Capas> {
    fija(abrir_animacion(ruta, dimensiones)?)
}

/// @brief Recupera el respaldo de una imagen fija.
pub fn recuperar_capas(ruta: &Path, dimensiones: Dimensiones) -> io::Result<Capas> {
    fija(recuperar_animacion(ruta, dimensiones)?)
}

/// @brief Guarda un solo fotograma con la frecuencia predeterminada.
pub fn guardar_capas(
    ruta: &Path,
    capa: &Capas,
    anterior: Option<&Capas>,
    cancelado: impl FnOnce() -> bool,
) -> io::Result<()> {
    guardar_animacion(
        ruta,
        &capa.clone().into(),
        anterior.cloned().map(Animacion::from).as_ref(),
        cancelado,
    )
}

/// @brief Extrae la única capa cuando cumple el contrato simple de formato 1.
/// @param capas Colección cargada.
/// @return `Capa` única o `InvalidData` si hay metadatos multicapa.
fn unica(capas: Capas) -> io::Result<Capa> {
    let activa = capas.activa();
    if capas.lista().len() != 1
        || activa.id != IdCapa(1)
        || !activa.visible
        || activa.opacidad != 255
        || !activa.es_basica()
    {
        return Err(invalido());
    }
    Ok(activa.pixeles.clone())
}

/// @brief Abre un proyecto simple de una sola capa sin descartar metadatos multicapa.
/// @param ruta Ruta del archivo `.trazo`.
/// @param dimensiones Dimensiones esperadas del lienzo.
/// @return `Capa` cargada o error de E/S / incompatibilidad.
pub fn abrir_proyecto(ruta: &Path, dimensiones: Dimensiones) -> io::Result<Capa> {
    unica(abrir_capas(ruta, dimensiones)?)
}

/// @brief Recupera un respaldo simple de una sola capa desde `.trazo.bak`.
/// @param ruta Ruta del proyecto principal `.trazo`.
/// @param dimensiones Dimensiones esperadas del lienzo.
/// @return `Capa` recuperada o error de E/S / incompatibilidad.
pub fn recuperar_proyecto(ruta: &Path, dimensiones: Dimensiones) -> io::Result<Capa> {
    unica(recuperar_capas(ruta, dimensiones)?)
}

/// @brief Guarda una capa única con los valores iniciales de formato 1.
/// @param ruta Ruta destino con extensión `.trazo`.
/// @param capa Capa a guardar.
/// @param anterior Versión previa esperada o `None` para archivo nuevo.
/// @param cancelado Predicado de cancelación previo a la publicación.
/// @return `Ok(())` o error de E/S / conflicto / cancelación.
pub fn guardar_proyecto(
    ruta: &Path,
    capa: &Capa,
    anterior: Option<&Capa>,
    cancelado: impl FnOnce() -> bool,
) -> io::Result<()> {
    guardar_capas(
        ruta,
        &Capas::inicial(capa.clone()),
        anterior.cloned().map(Capas::inicial).as_ref(),
        cancelado,
    )
}

#[cfg(test)]
mod pruebas {
    use super::{Dimensiones, leer_pose};
    #[test]
    fn rechazar_poses_truncadas_o_desconocidas() -> Result<(), trazo_core::Error> {
        let d = Dimensiones::crear(512, 320)?;
        for mut datos in [
            &[4, 1, 1][..],
            &[1, 13, 1],
            &[2, 1, 1, 0],
            &[3, 10, 0, 0, 0],
            &[3, 0, 0],
        ] {
            assert!(leer_pose(&mut datos, d).is_err());
        }
        Ok(())
    }
    #[test]
    fn rechazar_camino_libre_truncado_o_fuera_de_limites() -> std::io::Result<()> {
        let valido = [4u8, 0, 0, 0, 5, 0, 2, 0, 0, 0, 0, 0, 8, 0, 0, 0];
        let mut completo = valido.as_slice();
        assert!(super::leer_movimiento(&mut completo, true)?.is_some());
        assert!(completo.is_empty());
        assert!(super::leer_movimiento(&mut valido.as_slice(), false).is_err());
        for n in 0..valido.len() {
            assert!(super::leer_movimiento(&mut &valido[..n], true).is_err());
        }
        for (i, byte) in [(1, 255), (6, 0), (7, 255), (8, 1), (12, 0)] {
            let mut datos = valido;
            datos[i] = byte;
            assert!(super::leer_movimiento(&mut datos.as_slice(), true).is_err());
        }
        Ok(())
    }
}
