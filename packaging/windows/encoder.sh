#!/bin/bash
set -euo pipefail

# Ubuntu 24.04 con gcc-mingw-w64-x86-64-win32, nasm y pkg-config.
guion=$(realpath "$0")
destino=$PWD/encoder
mkdir -p "$destino"
trabajo=$(mktemp -d)
trap 'rm -rf "$trabajo"' EXIT
cd "$trabajo"
cp "$guion" encoder.sh
prefijo=$trabajo/lib
export PKG_CONFIG_LIBDIR=$prefijo/lib/pkgconfig

obtener() {
    git init -q "$1"
    git -C "$1" fetch --depth=1 "https://github.com/$2.git" "$3"
    git -C "$1" checkout -q --detach "$3"
}

obtener x264 mirror/x264 31e19f92f00c7003fa115047ce50978bc98c3a0d
obtener ffmpeg FFmpeg/FFmpeg 38b88335f99e76ed89ff3c93f877fdefce736c13
mkdir "$destino/../encoder-source"
tar --exclude=.git --exclude='*.[mM][dD]' -czf "$destino/../encoder-source/ffmpeg-x264.tar.gz" encoder.sh ffmpeg x264
(
    cd x264
    ./configure --host=x86_64-w64-mingw32 --cross-prefix=x86_64-w64-mingw32- \
        --prefix="$prefijo" --enable-static --disable-cli --disable-opencl
    make -j"$(nproc)"
    make install
)
cd ffmpeg
./configure --target-os=mingw32 --arch=x86_64 --cross-prefix=x86_64-w64-mingw32- \
    --pkg-config=pkg-config --pkg-config-flags=--static --extra-ldflags=-static \
    --disable-everything --disable-autodetect --disable-network --disable-doc \
    --disable-debug --disable-ffprobe --disable-ffplay --enable-gpl --enable-libx264 \
    --enable-encoder=libx264 --enable-decoder=rawvideo --enable-demuxer=rawvideo \
    --enable-muxer=mp4 --enable-protocol=file,pipe --enable-filter=scale,format
make -j"$(nproc)" ffmpeg.exe
x86_64-w64-mingw32-strip ffmpeg.exe
cp ffmpeg.exe "$destino/"
{
    echo 'FFmpeg 8.1.2 y x264 | GPL v2 o posterior'
    echo 'https://github.com/FFmpeg/FFmpeg/tree/38b88335f99e76ed89ff3c93f877fdefce736c13'
    echo 'https://github.com/mirror/x264/tree/31e19f92f00c7003fa115047ce50978bc98c3a0d'
    cat COPYING.GPLv2 ../x264/COPYING
} > "$destino/license.txt"
