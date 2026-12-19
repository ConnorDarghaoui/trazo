//! @file domain.rs
//! @brief Modelo de dominio rasterizado, errores y dimensiones.

mod brush;
mod document;
mod editing;
mod history;
mod layers;
mod tile;
mod warp;
pub use warp::{Deformacion, TipoDeformacion};

use std::fmt;

pub use brush::{Muestra, PuntaPincel, RADIO_MAXIMO_PX, Trazo};
pub use document::{
    Animacion, Documento, FPS_INICIALES, IdFotograma, Interpolacion, MAX_FOTOGRAMAS, MAX_PISTAS,
    Marca, Trayectoria,
};
pub use editing::{Mascara, Punto, Recorte, Regla};
pub use history::{BYTES_BLOQUE, Compresor, Editor, SinCompresion};
pub use layers::{
    AccionCapa, Camino, Capas, EntradaCapa, Exposicion, IdCapa, IdCarpeta, MAX_CAPAS,
    MAX_VERTICES_CAMINO, ModoMezcla, Movimiento, RutaLibre,
};
pub use tile::{BloqueRaster, Capa, LADO_BLOQUE_PX, Pixel};

const MAX_LADO_PX: u32 = 16_384;

/// @brief Fallos recuperables del dominio y de la representación por filas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// @brief Dimensión fuera del rango admitido por eje.
    DimensionInvalida,
    /// @brief Coordenada exterior a los límites del lienzo.
    FueraDelLienzo,
    /// @brief Radio de pincel superior al máximo permitido.
    RadioInvalido,
    /// @brief Identificador de fotograma ausente o expirado.
    FotogramaInexistente,
    /// @brief Selección u operación de capa no permitida.
    CapaInvalida,
    /// @brief Longitud de búfer distinta a la esperada.
    LongitudInvalida,
    /// @brief Fallo al reservar memoria o desbordamiento de contador.
    SinMemoria,
    /// @brief Operación que supera el presupuesto del historial.
    PresupuestoInsuficiente,
    /// @brief Datos de diferencia o parámetro de edición inválidos.
    DatosInvalidos,
    /// @brief Poses o capas incompatibles.
    PosesIncompatibles,
    /// @brief Hay poses intermedias editadas.
    ConfirmacionNecesaria,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::DimensionInvalida => "Dimensión de lienzo inválida",
            Self::FueraDelLienzo => "Posición exterior al lienzo",
            Self::RadioInvalido => "Radio de pincel inválido",
            Self::FotogramaInexistente => "Fotograma inexistente",
            Self::CapaInvalida => "Operación de capa no permitida",
            Self::LongitudInvalida => "Ancho de fila incorrecto",
            Self::SinMemoria => "No se pudo reservar memoria",
            Self::PresupuestoInsuficiente => "La operación supera el presupuesto del historial",
            Self::DatosInvalidos => "Diferencia de bloque inválida",
            Self::PosesIncompatibles => "Revisa el canal, la capa y la geometría de las poses",
            Self::ConfirmacionNecesaria => "Confirma el reemplazo de poses intermedias",
        })
    }
}
impl std::error::Error for Error {}

/// @brief Dimensiones validadas del lienzo en píxeles, con origen superior izquierdo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dimensiones {
    ancho_px: u32,
    alto_px: u32,
}
impl Dimensiones {
    /// @brief Construye dimensiones válidas en `[1, 16384]` por eje sin truncar.
    /// @param ancho_px Ancho solicitado en píxeles.
    /// @param alto_px Alto solicitado en píxeles.
    /// @return `Ok(Dimensiones)` o `Error::DimensionInvalida`.
    pub fn crear(ancho_px: u32, alto_px: u32) -> Result<Self, Error> {
        let intervalo = 1..=MAX_LADO_PX;
        if !intervalo.contains(&ancho_px) || !intervalo.contains(&alto_px) {
            return Err(Error::DimensionInvalida);
        }
        Ok(Self { ancho_px, alto_px })
    }

    /// @brief Devuelve el ancho del lienzo en píxeles.
    /// @return Ancho en píxeles.
    #[must_use]
    pub fn ancho_px(self) -> u32 {
        self.ancho_px
    }

    /// @brief Devuelve el alto del lienzo en píxeles.
    /// @return Alto en píxeles.
    #[must_use]
    pub fn alto_px(self) -> u32 {
        self.alto_px
    }
}
