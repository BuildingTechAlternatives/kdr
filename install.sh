#!/bin/sh
# kdr installer for Linux and macOS:
#   curl -fsSL https://raw.githubusercontent.com/BuildingTechAlternatives/kdr/main/install.sh | sh
# Puts the release binary in ~/.local/bin (override with KDR_BIN_DIR, pin with KDR_VERSION=0.2.0).
set -eu
REPO="BuildingTechAlternatives/kdr"
DEST="${KDR_BIN_DIR:-$HOME/.local/bin}"

case "$(uname -s)" in
  Linux) os=linux ;;
  Darwin) os=darwin ;;
  *) echo "kdr: unsupported OS $(uname -s); on Windows use install.ps1" >&2; exit 1 ;;
esac
case "$(uname -m)" in
  x86_64|amd64) arch=x86_64 ;;
  aarch64|arm64) arch=$([ "$os" = darwin ] && echo arm64 || echo aarch64) ;;
  *) echo "kdr: unsupported CPU $(uname -m)" >&2; exit 1 ;;
esac
asset="kdr-$os-$arch"

if [ -n "${KDR_VERSION:-}" ]; then
  base="https://github.com/$REPO/releases/download/v${KDR_VERSION#v}"
else
  base="https://github.com/$REPO/releases/latest/download"
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
echo "Downloading $asset…"
curl -fsSL "$base/$asset" -o "$tmp/kdr"
curl -fsSL "$base/SHA256SUMS" -o "$tmp/SHA256SUMS"

want="$(grep " $asset\$" "$tmp/SHA256SUMS" | cut -d' ' -f1)"
if command -v sha256sum >/dev/null 2>&1; then got="$(sha256sum "$tmp/kdr" | cut -d' ' -f1)"
else got="$(shasum -a 256 "$tmp/kdr" | cut -d' ' -f1)"; fi
if [ -z "$want" ] || [ "$want" != "$got" ]; then
  echo "kdr: checksum mismatch for $asset, not installing" >&2; exit 1
fi

mkdir -p "$DEST"
install -m755 "$tmp/kdr" "$DEST/kdr"
echo "Installed $("$DEST/kdr" --version) to $DEST/kdr"
case ":$PATH:" in
  *":$DEST:"*) ;;
  *) echo "Add it to your PATH:  export PATH=\"$DEST:\$PATH\"" ;;
esac
echo "Start it with:  kdr"
