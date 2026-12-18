"""Comprueba el ejecutable distribuido con un proyecto de ida y vuelta."""

import struct
import subprocess
import sys
import tempfile
import zipfile
import zlib
from pathlib import Path


def segmento(tipo, datos):
    return (
        struct.pack(">I", len(datos)) + tipo + datos
        + struct.pack(">I", zlib.crc32(tipo + datos))
    )


binario = Path(sys.argv[1]).resolve(strict=True)
if sys.platform == "win32":
    with binario.open("rb") as archivo:
        archivo.seek(0x3C)
        pe, = struct.unpack("<I", archivo.read(4))
        archivo.seek(pe)
        assert archivo.read(4) == b"PE\0\0"
        archivo.seek(pe + 24 + 68)
        subsistema, = struct.unpack("<H", archivo.read(2))
        assert subsistema == 2, "Se esperaba el subsistema gráfico de Windows"

pixel = bytes([20, 40, 60, 128])
firma = b"\x89PNG\r\n\x1a\n"
png = (
    firma + segmento(b"IHDR", struct.pack(">2I5B", 1, 1, 8, 6, 0, 0, 0))
    + segmento(b"IDAT", zlib.compress(b"\x00" + pixel)) + segmento(b"IEND", b"")
)
with tempfile.TemporaryDirectory() as carpeta:
    entrada, proyecto, salida = (Path(carpeta) / n for n in ("origen.png", "prueba.trazo", "salida.png"))
    entrada.write_bytes(png)
    subprocess.run([binario, "--importar-imagen", entrada, proyecto], check=True, timeout=30)
    args = [binario, "--exportar", proyecto, salida, "1", "1"]
    subprocess.run(args, check=True, timeout=30)
    archivo = salida.read_bytes()
    assert archivo[:8] == firma
    assert struct.unpack(">2I5B", archivo[16:29]) == (1, 1, 8, 6, 0, 0, 0)
    posicion, datos = 8, bytearray()
    while posicion < len(archivo):
        longitud, tipo = struct.unpack_from(">I4s", archivo, posicion)
        if tipo == b"IDAT":
            datos.extend(archivo[posicion + 8:posicion + 8 + longitud])
        posicion += longitud + 12
    # Un solo píxel tiene vecinos nulos para cualquier filtro PNG.
    assert zlib.decompress(datos)[1:] == pixel
    assert subprocess.run(args, timeout=30).returncode != 0
    assert salida.read_bytes() == archivo

    secuencia = salida.with_suffix(".zip")
    subprocess.run([*args[:3], secuencia, "1", "1"], check=True, timeout=30)
    with zipfile.ZipFile(secuencia) as archivo_zip:
        assert archivo_zip.read("frame_000000.png") == archivo

    if sys.platform == "win32":
        assert b"GPL" in subprocess.check_output([binario, "--licencias"], timeout=30)
        video = salida.with_suffix(".mp4")
        subprocess.run([*args[:3], video, "1", "1"], check=True, timeout=30)
        datos = video.read_bytes()
        assert datos[4:8] == b"ftyp" and b"avc1" in datos and b"mdat" in datos
