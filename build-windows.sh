#!/usr/bin/env bash
# Compila Lugh.exe para Windows desde WSL/Linux y lo deja en la raíz del proyecto.
# Requisitos (una sola vez):
#   rustup target add x86_64-pc-windows-gnu
#   zig en el PATH (https://ziglang.org/download/) y `cargo install cargo-zigbuild`
set -euo pipefail
cd "$(dirname "$0")"

# El directorio de compilación va fuera de /mnt/c: compilar sobre el disco de Windows es muy lento.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/lugh-target}"

cargo zigbuild --release --target x86_64-pc-windows-gnu
cp "$CARGO_TARGET_DIR/x86_64-pc-windows-gnu/release/lugh.exe" ./Lugh.exe
echo "Listo: $(pwd)/Lugh.exe"
