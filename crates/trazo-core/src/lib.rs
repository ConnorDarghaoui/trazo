#![forbid(unsafe_code)]
//! @file lib.rs
//! @brief Núcleo de dominio, puertos y casos de uso de TRAZO.

mod application;
mod domain;
mod ports;

pub use application::exportar_capa;
pub use domain::{
    AccionCapa, Animacion, BYTES_BLOQUE, BloqueRaster, Camino, Capa, Capas, Compresor, Deformacion,
    Dimensiones, Documento, Editor, EntradaCapa, Error, Exposicion, FPS_INICIALES, IdCapa,
    IdCarpeta, IdFotograma, Interpolacion, LADO_BLOQUE_PX, MAX_CAPAS, MAX_FOTOGRAMAS, MAX_PISTAS,
    MAX_VERTICES_CAMINO, Marca, Mascara, ModoMezcla, Movimiento, Muestra, Pixel, PuntaPincel,
    Punto, RADIO_MAXIMO_PX, Recorte, Regla, RutaLibre, SinCompresion, TipoDeformacion, Trayectoria,
    Trazo,
};
pub use ports::{DestinoImagen, Renderizador};
