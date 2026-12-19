//! @file compression.rs
//! @brief Compresión y descompresión de bloques LZ4 sin diccionario.

use trazo_core::{BYTES_BLOQUE, Compresor, Error};

/// @brief Compresor de bloques LZ4 sin diccionario orientado a rachas repetidas.
pub struct Lz4;

/// @brief Emite los bytes de extensión de longitud LZ4 cuando supera 15.
/// @param salida Búfer comprimido destino.
/// @param longitud Longitud total a codificar.
fn extender(salida: &mut Vec<u8>, longitud: usize) {
    if let Some(extra) = longitud.checked_sub(15) {
        salida.extend(std::iter::repeat_n(255, extra / 255));
        salida.push((extra % 255).to_le_bytes()[0]);
    }
}

/// @brief Extrae el siguiente byte del flujo comprimido.
/// @param entrada Cursor de entrada avanzado in situ.
/// @return Byte leído o `Error::DatosInvalidos` si el flujo terminó.
fn consumir(entrada: &mut &[u8]) -> Result<u8, Error> {
    let (valor, resto) = entrada.split_first().ok_or(Error::DatosInvalidos)?;
    *entrada = resto;
    Ok(*valor)
}

/// @brief Decodifica una longitud LZ4 a partir del nibble inicial.
/// @param entrada Cursor del flujo comprimido.
/// @param codigo Nibble base (`0..=15`).
/// @return Longitud acumulada o `Error::DatosInvalidos`.
fn longitud(entrada: &mut &[u8], codigo: u8) -> Result<usize, Error> {
    let mut total = usize::from(codigo);
    if codigo == 15 {
        loop {
            let siguiente = consumir(entrada)?;
            total += usize::from(siguiente);
            if siguiente < 255 {
                break;
            }
        }
    }
    Ok(total)
}

impl Compresor for Lz4 {
    fn comprimir(&self, datos: &[u8]) -> Result<Option<Vec<u8>>, Error> {
        if datos.len() != BYTES_BLOQUE {
            return Err(Error::LongitudInvalida);
        }
        let mut salida = Vec::new();
        salida
            .try_reserve_exact(datos.len() + datos.len() / 255 + 16)
            .map_err(|_| Error::SinMemoria)?;
        let mut inicio = 0;
        let mut i = 1;
        // LZ4 exige cinco literales finales y el último inicio a doce bytes del fin.
        while i + 12 <= datos.len() {
            if datos[i - 1] != datos[i] {
                i += 1;
                continue;
            }
            let mut fin = i + 1;
            let repeticion = [datos[i]; 16];
            for tramo in datos[fin..datos.len() - 5].as_chunks::<16>().0 {
                if *tramo != repeticion {
                    break;
                }
                fin += 16;
            }
            while fin < datos.len() - 5 && datos[fin] == datos[i] {
                fin += 1;
            }
            if fin - i < 4 {
                i = fin + 1;
                continue;
            }
            let literales = i - inicio;
            let repetidos = fin - i - 4;
            salida.push((literales.min(15) * 16 + repetidos.min(15)).to_le_bytes()[0]);
            extender(&mut salida, literales);
            salida.extend_from_slice(&datos[inicio..i]);
            salida.extend_from_slice(&1u16.to_le_bytes());
            extender(&mut salida, repetidos);
            inicio = fin;
            i = fin + 1;
        }
        let finales = datos.len() - inicio;
        salida.push((finales.min(15) * 16).to_le_bytes()[0]);
        extender(&mut salida, finales);
        salida.extend_from_slice(&datos[inicio..]);
        Ok((salida.len() < datos.len()).then_some(salida))
    }

    fn descomprimir(&self, mut datos: &[u8], destino: &mut [u8]) -> Result<(), Error> {
        if destino.len() != BYTES_BLOQUE || datos.len() > BYTES_BLOQUE + BYTES_BLOQUE / 255 + 16 {
            return Err(Error::LongitudInvalida);
        }
        let mut i = 0;
        loop {
            let codigo = consumir(&mut datos)?;
            let cantidad = longitud(&mut datos, codigo >> 4)?;
            let (literales, resto) = datos
                .split_at_checked(cantidad)
                .ok_or(Error::DatosInvalidos)?;
            destino
                .get_mut(i..i + cantidad)
                .ok_or(Error::DatosInvalidos)?
                .copy_from_slice(literales);
            i += cantidad;
            datos = resto;
            if datos.is_empty() {
                return if i == destino.len() && cantidad >= 5 {
                    Ok(())
                } else {
                    Err(Error::DatosInvalidos)
                };
            }
            let distancia = usize::from(u16::from_le_bytes([
                consumir(&mut datos)?,
                consumir(&mut datos)?,
            ]));
            let largo = 4 + longitud(&mut datos, codigo & 15)?;
            if distancia == 0
                || distancia > i
                || i + 12 > destino.len()
                || i + largo > destino.len() - 5
            {
                return Err(Error::DatosInvalidos);
            }
            if distancia == 1 {
                let valor = destino[i - 1];
                destino[i..i + largo].fill(valor);
            } else {
                for j in i..i + largo {
                    destino[j] = destino[j - distancia];
                }
            }
            i += largo;
        }
    }
}
