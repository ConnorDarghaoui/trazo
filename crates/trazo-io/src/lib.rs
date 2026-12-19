#![forbid(unsafe_code)]
//! @file lib.rs
//! @brief Persistencia de proyectos, compresión LZ4 y salida PAM.

mod compression;
mod media;
mod persistence;

use std::io::{self, Write};

use trazo_core::{DestinoImagen, Dimensiones, Error, Pixel};

pub use compression::Lz4;
pub use media::{exportar, importar_imagen, importar_punta};
pub use persistence::{
    abrir_animacion, abrir_capas, abrir_fotograma, abrir_proyecto, autoguardar, guardar_animacion,
    guardar_capas, guardar_incremental, guardar_proyecto, importar_legacy, recuperar_animacion,
    recuperar_autoguardado, recuperar_capas, recuperar_proyecto,
};

/// @brief Errores de dominio o de E/S durante la exportación secuencial.
#[derive(Debug)]
pub enum ErrorSalida {
    /// @brief Error originado en el dominio al leer la capa.
    Dominio(Error),
    /// @brief Error de escritura en el destino subyacente.
    Escritura(io::Error),
}
impl From<Error> for ErrorSalida {
    fn from(error: Error) -> Self {
        Self::Dominio(error)
    }
}
impl From<io::Error> for ErrorSalida {
    fn from(error: io::Error) -> Self {
        Self::Escritura(error)
    }
}
impl std::fmt::Display for ErrorSalida {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Dominio(e) => e.fmt(f),
            Self::Escritura(e) => e.fmt(f),
        }
    }
}
impl std::error::Error for ErrorSalida {}

/// @brief Adaptador de escritura secuencial PAM P7 (`RGB_ALPHA`) sin búfer de imagen completa.
pub struct SalidaPam<E>(pub E);
impl<E: Write> DestinoImagen for SalidaPam<E> {
    type Fallo = ErrorSalida;
    fn iniciar(&mut self, dimensiones: Dimensiones) -> Result<(), Self::Fallo> {
        writeln!(
            self.0,
            "P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR",
            dimensiones.ancho_px(),
            dimensiones.alto_px()
        )?;
        Ok(())
    }
    fn escribir_fila(&mut self, fila: &[Pixel]) -> Result<(), Self::Fallo> {
        self.0.write_all(fila.as_flattened())?;
        Ok(())
    }
    fn finalizar(&mut self) -> Result<(), Self::Fallo> {
        self.0.flush()?;
        Ok(())
    }
}
