"""Comprueba el grafo de compilación y los lints de los paquetes propios."""

import json
import subprocess
import tomllib
from pathlib import Path

RAIZ = Path(__file__).resolve().parents[1]
PERMITIDAS = {
    "trazo-core": set(),
    "trazo-io": {"trazo-core"},
    "trazo-render": {"trazo-core"},
    "trazo-desktop": {"trazo-core", "trazo-io", "trazo-render"},
}


def verificar():
    """Incluye dependencias de desarrollo, compilación y plataformas opcionales."""
    comando = ["cargo", "metadata", "--locked", "--format-version", "1", "--no-deps"]
    datos = json.loads(subprocess.check_output(comando, cwd=RAIZ))
    paquetes = datos["packages"]
    raiz = tomllib.loads((RAIZ / "Cargo.toml").read_text(encoding="utf-8"))
    if raiz["workspace"]["lints"]["rust"]["unsafe_code"] != "forbid":
        raise SystemExit("Falta la prohibición de unsafe.")
    if {p["name"] for p in paquetes} != set(PERMITIDAS):
        raise SystemExit("El conjunto de paquetes difiere de la arquitectura definida.")
    for paquete in paquetes:
        nombre = paquete["name"]
        archivo = Path(paquete["manifest_path"])
        manifiesto = tomllib.loads(archivo.read_text(encoding="utf-8"))
        if not manifiesto.get("lints", {}).get("workspace"):
            raise SystemExit(f"{nombre} debe heredar los lints.")
        internas = {d["name"] for d in paquete["dependencies"] if d["name"] in PERMITIDAS}
        if internas != PERMITIDAS[nombre]:
            raise SystemExit(f"Revisar las dependencias de {nombre}: {internas}")
    print("Arquitectura y herencia de lints verificadas.")


if __name__ == "__main__":
    verificar()
