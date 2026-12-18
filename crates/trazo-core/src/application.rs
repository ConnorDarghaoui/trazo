//! @file application.rs
//! @brief Casos de uso independientes de plataforma.

use crate::{Capa, DestinoImagen, Error, Renderizador};

/// @brief Exporta una capa fila a fila con una sola fila auxiliar.
/// @param capa Capa fuente en formato RGBA8.
/// @param motor Renderizador que materializa cada fila.
/// @param destino Receptor secuencial; debe descartar salida parcial si ocurre un error.
/// @return `Ok(())` al finalizar o el fallo del adaptador/dominio.
pub fn exportar_capa<D: DestinoImagen>(
    capa: &Capa,
    motor: &impl Renderizador,
    destino: &mut D,
) -> Result<(), D::Fallo> {
    let dimensiones = capa.dimensiones();
    let ancho = usize::try_from(dimensiones.ancho_px()).map_err(|_| Error::DimensionInvalida)?;
    let mut fila = vec![[0; 4]; ancho];
    destino.iniciar(dimensiones)?;
    for y in 0..dimensiones.alto_px() {
        motor.representar_fila(capa, y, &mut fila)?;
        destino.escribir_fila(&fila)?;
    }
    destino.finalizar()
}
