#!/usr/bin/env bash
# Compila Lugh para Linux (x86_64) y deja el ejecutable `Lugh-linux` en la raíz del proyecto.
# Solo hace falta Rust (en Arch: sudo pacman -S --needed rust).
# Si además está cargo-zigbuild, el binario sirve para cualquier distribución con glibc 2.17
# o posterior; sin él, solo para sistemas tan recientes como este.
set -euo pipefail
cd "$(dirname "$0")"

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/lugh-target}"

# LTO completo y una sola unidad de compilación: el ejecutable pesa unos 5 MB menos con el
# mismo código y opt-level, a cambio de que compilar tarde bastante más.
export CARGO_PROFILE_RELEASE_LTO=fat
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1

if command -v cargo-zigbuild >/dev/null; then
    cargo zigbuild --release --target x86_64-unknown-linux-gnu.2.17
    bin="$CARGO_TARGET_DIR/x86_64-unknown-linux-gnu/release/lugh"
else
    cargo build --release
    bin="$CARGO_TARGET_DIR/release/lugh"
fi
# Con `install` se sustituye el archivo aunque Lugh esté abierto.
install -m755 "$bin" ./Lugh-linux
echo "Listo: $(pwd)/Lugh-linux"
echo "Para añadirlo al lanzador: ./Lugh-linux --instalar"
