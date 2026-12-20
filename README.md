<div align="center">

# TRAZO

**Dibuja por capas y anima fotograma a fotograma en Windows y Linux.**

[![Versión](https://img.shields.io/github/v/release/ConnorDarghaoui/trazo?include_prereleases&label=versi%C3%B3n&color=8866cc)](https://github.com/ConnorDarghaoui/trazo/releases)
[![CI](https://github.com/ConnorDarghaoui/trazo/actions/workflows/checks.yml/badge.svg?branch=main)](https://github.com/ConnorDarghaoui/trazo/actions/workflows/checks.yml)
[![Estrellas](https://img.shields.io/github/stars/ConnorDarghaoui/trazo?style=flat&logo=github&label=estrellas&color=efad46)](https://github.com/ConnorDarghaoui/trazo/stargazers)
[![Descargas](https://img.shields.io/github/downloads/ConnorDarghaoui/trazo/total?label=descargas&color=328c83)](https://github.com/ConnorDarghaoui/trazo/releases)

[Descargar](#descargar) · [Ejemplos](#ejemplos) · [Atajos](#atajos) · [Compilar](#compilar) · [Informar de un fallo](https://github.com/ConnorDarghaoui/trazo/issues/new/choose)

![Duna bajo la guirnalda mientras el cabezal recorre los 16 fotogramas en TRAZO](assets/screenshots/christmas.gif)

[**Navidad con Duna**](assets/examples/navidad.trazo?raw=1) · 16 fotogramas · 4 fps · 4 segundos

</div>

## Descargar

**7.0.0-alpha.7** · Versión preliminar de 64 bits. Conserva una copia de tus proyectos.

| Sistema | Descarga |
| --- | --- |
| Windows x64 | [Instalador](https://github.com/ConnorDarghaoui/trazo/releases/download/v7.0.0-alpha.7/trazo-7.0.0-alpha.7-windows-x64-setup.exe) · [Portable](https://github.com/ConnorDarghaoui/trazo/releases/download/v7.0.0-alpha.7/trazo-7.0.0-alpha.7-windows-x64.exe) |
| Debian 13 amd64 | [Paquete .deb](https://github.com/ConnorDarghaoui/trazo/releases/download/v7.0.0-alpha.7/trazo_7.0.0-alpha.7_amd64.deb) |
| Arch Linux x86_64 | [Paquete .pkg.tar.zst](https://github.com/ConnorDarghaoui/trazo/releases/download/v7.0.0-alpha.7/trazo-7.0.0alpha.7-1-x86_64.pkg.tar.zst) |

[Ver todas las versiones](https://github.com/ConnorDarghaoui/trazo/releases) · [Comprobar SHA-256](https://github.com/ConnorDarghaoui/trazo/releases/download/v7.0.0-alpha.7/SHA256SUMS)

En Windows, elige el instalador o abre el portable directamente. Ambos incluyen FFmpeg y están sin firmar. La ventana requiere Vulkan o, en Windows, Direct3D 12.

## Ejemplos

| Edición por capas | Deformación por malla |
| :--- | :--- |
| ![Retrato de Duna a lápiz de color, con las orejas erguidas y el pecho blanco](assets/screenshots/portrait.png) | ![Acuarela de Duna en pleno salto hacia una pelota](assets/screenshots/jump.png) |
| **[Retrato a lápiz](assets/examples/portrait.trazo?raw=1)** · Oculta la capa 3 para quitar las estrellas. El retrato y el fondo quedan intactos. | **[Salto en acuarela](assets/examples/jump.trazo?raw=1)** · Arrastra el nodo de la cola en la capa 2. La pelota queda en su sitio. |

<details>
<summary>Ver las capas del retrato en TRAZO</summary>

![Las estrellas, Duna y el fondo en tres capas independientes](assets/screenshots/editor.png)

</details>

<details>
<summary>Ver la malla del salto en TRAZO</summary>

![Malla de cinco por cuatro celdas con un nodo elevado sobre la cola de Duna](assets/screenshots/mesh.png)

Pulsa **Quitar pose** para recuperar el dibujo original.

</details>

## Tu primera animación

1. Dibuja con el **Pincel** y pulsa **Duplicar** en la línea de tiempo.
2. Activa **Papel cebolla** para ver el dibujo anterior mientras haces el siguiente.
3. Pulsa **Reproducir** y ajusta los fps. Guarda el proyecto como `.trazo`.
4. Para compartirlo, escribe `animacion.gif` en **Imagen o secuencia** y pulsa **Exportar**.

Para exportar MP4 en Linux, instala FFmpeg con `libx264`. Las secuencias PNG en ZIP requieren `tar.exe` en Windows o `bsdtar` en Linux.

## Atajos

| Acción | Control |
| --- | --- |
| Pincel y borrador | `B` y `E` |
| Deshacer | `Ctrl+Z` |
| Acercar o alejar | Rueda sobre el lienzo |
| Desplazar la vista | `Espacio` y arrastre |
| Fotograma anterior o siguiente | `,` y `.` |
| Ir al primer o último fotograma | `Inicio` y `Fin` |
| Seleccionar un tramo | `Mayús` y clic |

Arrastra una miniatura para cambiar su posición o moverla a otro canal. **Plegar grupo** oculta sus miniaturas sin borrar los dibujos.

## Compilar

Instala Rust con rustup y un enlazador nativo. En Windows usa las herramientas de compilación de Visual Studio para MSVC.

```sh
git clone https://github.com/ConnorDarghaoui/trazo.git
cd trazo
cargo run --release --locked -p trazo-desktop -- --ventana
```

La compilación estándar usa FFmpeg externo. Para reproducir los ejecutables de Windows, sigue los trabajos `codificador` y `windows` del [flujo de compilación](.github/workflows/checks.yml).

TRAZO usa Rust, egui, winit y wgpu. El motor compone las capas por CPU y comparte los bloques de píxeles hasta que se editan.
