//! @file media.rs
//! @brief Ensamblaje de composición y exportación sin recursos de interfaz.

use std::io;
use std::path::Path;

use trazo_core::{Animacion, Documento};
use trazo_render::MotorCpu;

/// @brief Exporta la composición actual o la secuencia completa según la extensión.
pub(crate) fn exportar_animacion(
    ruta: &Path,
    animacion: &Animacion,
    actual: usize,
    cancelar: impl Fn() -> bool,
) -> io::Result<()> {
    let documento = Documento::desde_animacion(animacion);
    let d = animacion.dimensiones();
    let tamano = [d.ancho_px() as usize, d.alto_px() as usize];
    let secuencia = ruta.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        ["gif", "zip", "mp4"]
            .iter()
            .any(|f| e.eq_ignore_ascii_case(f))
    });
    let duracion = (0..documento.pistas())
        .map(|p| documento.duracion(p))
        .max()
        .unwrap_or(1);
    if !secuencia && actual >= duracion {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Tiempo fuera de la secuencia",
        ));
    }
    let cantidad = if secuencia { duracion } else { 1 };
    trazo_io::exportar(
        ruta,
        d,
        animacion.fps(),
        cantidad,
        |i| {
            MotorCpu
                .componer_pistas(
                    &documento,
                    if secuencia { i } else { actual },
                    None,
                    [0, 0],
                    tamano,
                )
                .map_err(io::Error::other)
        },
        cancelar,
    )
}
