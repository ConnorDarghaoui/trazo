<div align="center">

# TRAZO

**Dibujo y animación 2D fotograma a fotograma para Windows y Linux.**

[![Versión](https://img.shields.io/github/v/release/ConnorDarghaoui/trazo?include_prereleases&label=versi%C3%B3n&color=8866cc)](https://github.com/ConnorDarghaoui/trazo/releases)
[![CI](https://github.com/ConnorDarghaoui/trazo/actions/workflows/checks.yml/badge.svg?branch=main)](https://github.com/ConnorDarghaoui/trazo/actions/workflows/checks.yml)
[![Estrellas](https://img.shields.io/github/stars/ConnorDarghaoui/trazo?style=flat&logo=github&label=estrellas&color=efad46)](https://github.com/ConnorDarghaoui/trazo/stargazers)
[![Descargas](https://img.shields.io/github/downloads/ConnorDarghaoui/trazo/total?label=descargas&color=328c83)](https://github.com/ConnorDarghaoui/trazo/releases)
[![Forks](https://img.shields.io/github/forks/ConnorDarghaoui/trazo?label=forks&color=517bc2)](https://github.com/ConnorDarghaoui/trazo/forks)

[Descargar](#descargar) · [Primeros pasos](#primeros-pasos) · [Compilar](#compilar) · [Informar de un fallo](https://github.com/ConnorDarghaoui/trazo/issues/new/choose)

</div>

![TRAZO reproduce las luces navideñas mientras avanza el cabezal por los 16 fotogramas](assets/screenshots/christmas.gif)

La animación de las luces se creó en TRAZO sobre una ilustración importada. El cabezal recorre 16 fotogramas a 4 fps.

![Editor de TRAZO con un paisaje al atardecer, capas, selector de color y ocho fotogramas a 12 fps](assets/screenshots/editor.png)

## Descargar

**7.0.0-alpha.4** · Versión preliminar para equipos de 64 bits. Conserva una copia de tus proyectos.

| Sistema | Descarga |
| --- | --- |
| Windows x64 | [Instalador](https://github.com/ConnorDarghaoui/trazo/releases/download/v7.0.0-alpha.4/trazo-7.0.0-alpha.4-windows-x64-setup.exe) · [Portable](https://github.com/ConnorDarghaoui/trazo/releases/download/v7.0.0-alpha.4/trazo-7.0.0-alpha.4-windows-x64.exe) |
| Debian 13 amd64 | [Paquete .deb](https://github.com/ConnorDarghaoui/trazo/releases/download/v7.0.0-alpha.4/trazo_7.0.0-alpha.4_amd64.deb) |
| Arch Linux x86_64 | [Paquete .pkg.tar.zst](https://github.com/ConnorDarghaoui/trazo/releases/download/v7.0.0-alpha.4/trazo-7.0.0alpha.4-1-x86_64.pkg.tar.zst) |

[Ver todas las versiones](https://github.com/ConnorDarghaoui/trazo/releases) · [Comprobar SHA-256](https://github.com/ConnorDarghaoui/trazo/releases/download/v7.0.0-alpha.4/SHA256SUMS)

Los ejecutables de Windows están sin firmar. La ventana requiere un controlador compatible con Vulkan o, en Windows, Direct3D 12.

## Primeros pasos

1. **Dibuja** con el pincel (`B`). Ajusta el radio y el color a la derecha. Usa `E` para borrar y `Ctrl+Z` para deshacer.
2. **Anima** con **Duplicar** en la barra inferior. Activa **Cebolla** para ver el fotograma anterior mientras dibujas el siguiente.
3. **Guarda** el proyecto en `.trazo`. En **Imagen o secuencia**, escribe un nombre terminado en `.gif` y pulsa **Exportar** para compartir la animación.

El lienzo de esta alfa mide 512 × 320 px. Admite hasta 16 capas, ocho modos de mezcla, selección rectangular, lazo y reglas de perspectiva.

### Lienzo y tiempo

- **Presión**. Auto usa los datos del lápiz y el radio completo con ratón. Fija ignora el sensor. Simulada afina las puntas al soltar.
- **Vista**. Amplía con la rueda sobre el dibujo. Mantén Espacio y arrastra para desplazar. Pulsa Ajustar para volver a encuadrar.
- **Montaje**. Arrastra la regla para recorrer la animación. Mueve una miniatura sobre otra de la misma pista para reordenar los dibujos. Los grupos y espacios conservan su posición. Deshaz con `Ctrl+Z`.
- **Selección**. Usa Ctrl/Cmd para alternar fotogramas y Mayús para seleccionar un tramo. Pulsa Eliminar y confirma.
- **Grupos**. Usa Plegar grupo y Desplegar grupo para cambiar la vista de la línea de tiempo.
- **Navegación**. Usa las flechas, coma y punto para avanzar o retroceder. Inicio y Fin saltan a los extremos.

### Deformación por malla

Mueve los nodos para cambiar la pose. Puedes ajustar la malla antes de rasterizar o interpolar entre dos poses.

![Malla de tres por tres celdas sobre el paisaje con un nodo desplazado y los controles de pose a la derecha](assets/screenshots/mesh.png)

El portable y el instalador de Windows incluyen FFmpeg con x264 para exportar MP4. Basta descargar uno de los dos. En Linux necesitas FFmpeg con `libx264`. Las secuencias PNG en ZIP usan `tar.exe` en Windows y `bsdtar` en Linux.

## Compilar

Instala Rust con rustup y un enlazador nativo. En Windows usa las herramientas de compilación de Visual Studio para MSVC.

```sh
git clone https://github.com/ConnorDarghaoui/trazo.git
cd trazo
cargo run --release --locked -p trazo-desktop -- --ventana
```

La compilación estándar usa FFmpeg externo. Para reproducir los ejecutables de Windows, sigue los trabajos `codificador` y `windows` del [flujo de compilación](.github/workflows/checks.yml).

TRAZO usa Rust, egui, winit y wgpu. El motor compone las capas por CPU y comparte los bloques de píxeles hasta que se editan.
