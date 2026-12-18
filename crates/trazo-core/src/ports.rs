//! @file ports.rs
//! @brief Puertos de salida del dominio.

use crate::{Capa, Dimensiones, Error, Pixel};

/// @brief Puerto de lectura de filas RGBA8 desde una capa.
pub trait Renderizador {
    /// @brief Llena una fila del ancho exacto de la capa.
    /// @param capa Capa de origen.
    /// @param y Índice de fila desde la parte superior.
    /// @param fila Búfer destino de longitud igual al ancho del lienzo.
    /// @return `Ok(())` o `Error` si la fila o longitud son inválidas.
    fn representar_fila(&self, capa: &Capa, y: u32, fila: &mut [Pixel]) -> Result<(), Error>;
}

/// @brief Puerto receptor de una imagen completa, fila a fila.
pub trait DestinoImagen {
    /// @brief Error del adaptador, convertible desde errores del dominio.
    type Fallo: From<Error>;

    /// @brief Inicia la salida con las dimensiones del lienzo.
    /// @param dimensiones Ancho y alto de la imagen en píxeles.
    /// @return `Ok(())` o fallo de inicialización.
    fn iniciar(&mut self, dimensiones: Dimensiones) -> Result<(), Self::Fallo>;

    /// @brief Escribe la siguiente fila de píxeles RGBA8.
    /// @param fila Segmento de píxeles de longitud igual al ancho.
    /// @return `Ok(())` o fallo de escritura.
    fn escribir_fila(&mut self, fila: &[Pixel]) -> Result<(), Self::Fallo>;

    /// @brief Confirma y vacía la salida pendiente.
    /// @return `Ok(())` o fallo al confirmar la escritura.
    fn finalizar(&mut self) -> Result<(), Self::Fallo>;
}
