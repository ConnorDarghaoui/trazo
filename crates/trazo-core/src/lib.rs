#![forbid(unsafe_code)]
//! @file lib.rs
//! @brief Núcleo de dominio, puertos y casos de uso de TRAZO.

mod application;
mod domain;
mod ports;

pub use application::exportar_capa;
pub use domain::{
    AccionCapa, Animacion, BYTES_BLOQUE, BloqueRaster, Capa, Capas, Compresor, Deformacion,
    Dimensiones, Documento, Editor, EntradaCapa, Error, Exposicion, FPS_INICIALES, IdCapa,
    IdCarpeta, IdFotograma, Interpolacion, LADO_BLOQUE_PX, MAX_CAPAS, MAX_FOTOGRAMAS, MAX_PISTAS,
    Marca, Mascara, ModoMezcla, Muestra, Pixel, Punto, RADIO_MAXIMO_PX, Recorte, Regla,
    SinCompresion, TipoDeformacion, Trayectoria, Trazo,
};
pub use ports::{DestinoImagen, Renderizador};
