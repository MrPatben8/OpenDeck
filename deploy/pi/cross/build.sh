#!/usr/bin/env bash
# Cross-compile the release binary for a Pi inside a throwaway container.
#
#   build.sh [aarch64|armv6] [extra cargo args]
# Both builds enable the SDL render backend (OPENDECK_RENDERER=sdl), the only
# one the VideoCore IV boards can use; wgpu stays in for the Pi 4/5. The
# aarch64 build also splits stems on the device (separate-native: HTDemucs
# in plain Rust, OPENDECK_SEPARATE_MODEL=…/htdemucs.safetensors).
#     aarch64  64-bit Pi OS (Pi 3/4/5, Zero 2 W)        — default
#     armv6    32-bit Pi OS on a Pi Zero W / Pi 1; needs target/pi-sysroot
#              from sysroot-from-pi.sh first
#     r36      RK3326 handhelds (R36S, R36 Ultra): aarch64 against glibc
#              2.31 for ArkOS and kin, SDL renderer only (no stems: 1 GB RAM);
#              output in target/r36/ so it never overwrites the Pi build
#     x86_64   Debian 13 (trixie) PC / NUC, built from an Apple Silicon Mac;
#              FEATURES=… overrides the default (renderer-sdl)
#
# The repo is bind-mounted, and so is the host's cargo download cache
# (~/.cargo/registry + git), so nothing is fetched twice and the git
# dependencies already on this box are reused.
set -euo pipefail
cd "$(dirname "$0")/../../.."
arch=${1:-aarch64}; [ $# -gt 0 ] && shift
case "$arch" in
  aarch64) IMG=opendeck-cross-aarch64; DF=Dockerfile;       TARGET=aarch64-unknown-linux-gnu; STRIP=aarch64-linux-gnu-strip
           FEATURES=renderer-sdl,separate-native ;;
  armv6)   IMG=opendeck-cross-armv6;   DF=Dockerfile.armv6; TARGET=arm-unknown-linux-gnueabihf; STRIP=arm-linux-gnueabihf-strip
           FEATURES=renderer-sdl
           [ -d target/pi-sysroot/usr/lib ] || { echo "no target/pi-sysroot — run deploy/pi/cross/sysroot-from-pi.sh <pi-host> first" >&2; exit 1; } ;;
  r36)     IMG=opendeck-cross-r36;     DF=Dockerfile.r36;   TARGET=aarch64-unknown-linux-gnu; STRIP=aarch64-linux-gnu-strip
           FEATURES=renderer-sdl; export CARGO_TARGET_DIR_OVERRIDE=/work/target/r36 ;;
  x86_64)  IMG=opendeck-cross-x86_64;  DF=Dockerfile.x86_64; TARGET=x86_64-unknown-linux-gnu; STRIP=x86_64-linux-gnu-strip
           FEATURES=${FEATURES:-renderer-sdl} ;;
  *) echo "unknown arch $arch (aarch64|armv6|r36|x86_64)" >&2; exit 2 ;;
esac
docker image inspect "$IMG" >/dev/null 2>&1 || docker build -t "$IMG" -f "deploy/pi/cross/$DF" deploy/pi/cross
mkdir -p ~/.cargo/registry ~/.cargo/git
run() { docker run --rm -u "$(id -u):$(id -g)" -e HOME=/tmp \
          ${OPENDECK_VERSION:+-e OPENDECK_VERSION="$OPENDECK_VERSION"} \
          ${CARGO_TARGET_DIR_OVERRIDE:+-e CARGO_TARGET_DIR="$CARGO_TARGET_DIR_OVERRIDE"} \
          -v "$PWD":/work \
          -v "$HOME/.cargo/registry":/cargo-home/registry -v "$HOME/.cargo/git":/cargo-home/git \
          "$IMG" "$@"; }
run cargo build --release -p opendeck-app --features "$FEATURES" --target "$TARGET" "$@"
out=target; [ "$arch" = r36 ] && out=target/r36
run "$STRIP" -o "$out/$TARGET/release/opendeck-stripped" "$out/$TARGET/release/opendeck"
ls -la "$out/$TARGET/release/opendeck" "$out/$TARGET/release/opendeck-stripped"
# The newest glibc symbol version the binary asks for: the oldest system it runs on.
run sh -c "aarch64-linux-gnu-objdump -T $out/$TARGET/release/opendeck-stripped 2>/dev/null | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1" || true
