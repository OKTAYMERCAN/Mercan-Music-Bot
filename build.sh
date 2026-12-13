#!/usr/bin/env bash
# Linux and macOS: builds the bot and copies it into the dist folder.
set -e
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
# Homebrew does not put rustup on PATH by itself (macOS).
for dir in /opt/homebrew/opt/rustup/bin /usr/local/opt/rustup/bin; do
  if [ -d "$dir" ]; then export PATH="$dir:$PATH"; fi
done

command -v cargo >/dev/null || { echo "ERROR: Rust is not installed. See README.md"; exit 1; }
command -v cmake >/dev/null || { echo "ERROR: CMake is not installed. See README.md"; exit 1; }

# Build the Opus audio library from source and link it into the program, so the
# result does not depend on anything installed on this computer.
export OPUS_BUNDLED=1 OPUS_STATIC=1

cargo build --release
mkdir -p dist
rm -f dist/mercan-music-bot   # a copy that is still running cannot be overwritten
cp target/release/mercan-music-bot dist/
cp THIRD_PARTY_LICENSES.md dist/

echo
echo "Done. Start the bot with:  ./dist/mercan-music-bot"
