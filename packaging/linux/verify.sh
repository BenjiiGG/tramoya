#!/usr/bin/env bash
# Compila, prueba, empaqueta e instala Tramoya en una Ubuntu 26.04 limpia, y
# graba unos segundos de una pantalla X11 virtual con el motor de verdad.
#
#   docker run --rm -v "$PWD":/src:ro -v "$PWD/dist":/out ubuntu:26.04 \
#     bash /src/packaging/linux/verify.sh
#
# Pensado para un contenedor desechable: instala paquetes del sistema.
set -euo pipefail

src=${SRC:-/src}
out=${OUT:-/out}
work=/tmp/tramoya
export DEBIAN_FRONTEND=noninteractive CARGO_TARGET_DIR=/tmp/target CARGO_TERM_COLOR=never

echo "== dependencias"
apt-get update -q
apt-get install -yq --no-install-recommends \
  build-essential ca-certificates curl dpkg-dev ffmpeg git libfontconfig1-dev \
  libgl1-mesa-dri libxkbcommon-dev obs-studio pkg-config pulseaudio x11-apps \
  xauth xvfb
command -v cargo >/dev/null || {
  curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal -c clippy
  . "$HOME/.cargo/env"
}

echo "== copia del código"
mkdir -p "$work"
tar -C "$src" --exclude=./target --exclude=./stage --exclude=./dist --exclude=./.git -cf - . | tar -C "$work" -xf -
cd "$work"

echo "== pruebas"
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace

echo "== paquete"
cargo xtask package
apt-get install -yq --no-install-recommends ./dist/*.deb
tramoya-mcp --version
if ldd /usr/bin/tramoya | grep "not found"; then exit 1; fi

echo "== captura y grabación en X11"
cargo build --locked --release -p tramoya-engine --example smoke
# Sonido de mentira: el motor necesita un servidor, no una tarjeta.
pulseaudio --start --exit-idle-time=-1 || true
rec=/tmp/grabacion
mkdir -p "$rec"
xvfb-run -a -s "-screen 0 1280x720x24 +extension GLX" bash -c "
  xeyes -geometry 600x500+300+100 2>/dev/null &
  $CARGO_TARGET_DIR/release/examples/smoke --secs 5 --out $rec"
file=$(find "$rec" -name '*.mp4' | head -1)
ffprobe -v error -show_entries stream=codec_name,width,height,nb_frames -show_entries format=duration -of compact "$file"
# La mitad de arriba no lleva el rótulo: si sale de un solo color, no captura.
range=$(ffmpeg -v error -ss 2 -i "$file" -frames:v 1 -vf "crop=iw:ih/2:0:0,signalstats,metadata=print:file=-" -f null - |
  awk -F= '/YMIN/{a=$2} /YMAX/{b=$2} END{print b-a}')
echo "contraste de la imagen: $range"
[ "${range%.*}" -gt 40 ]

if [ -d "$out" ]; then cp dist/*.deb "$out/"; fi
echo "== todo correcto"
