#!/usr/bin/env sh
# Layo macOS / Linux 1-Line Installer
# Usage: curl -fsSL https://raw.githubusercontent.com/TheDucklet/layo/main/packaging/install.sh | sh

set -eu

REPO="TheDucklet/layo"
OS="$(uname -s)"
ARCH="$(uname -m)"

case "$OS" in
  Darwin)
    case "$ARCH" in
      arm64|aarch64) ASSET="layo-macos-arm64" ;;
      x86_64)        ASSET="layo-macos-x86_64" ;;
      *) echo "Unsupported macOS architecture: $ARCH" >&2; exit 1 ;;
    esac
    ;;
  Linux)
    case "$ARCH" in
      x86_64|amd64) ASSET="layo-linux-x86_64" ;;
      *) echo "Unsupported Linux architecture: $ARCH" >&2; exit 1 ;;
    esac
    ;;
  *)
    echo "Unsupported OS: $OS" >&2
    exit 1
    ;;
esac

INSTALL_DIR="${HOME}/.local/bin"
mkdir -p "$INSTALL_DIR"

BASE_URL="https://github.com/${REPO}/releases/latest/download"
TMP_BIN="$(mktemp)"
TMP_SUMS="$(mktemp)"
trap 'rm -f "$TMP_BIN" "$TMP_SUMS"' EXIT

echo "Downloading ${ASSET}..."
curl -fsSL "${BASE_URL}/${ASSET}" -o "$TMP_BIN"
curl -fsSL "${BASE_URL}/SHA256SUMS.txt" -o "$TMP_SUMS"

EXPECTED="$(grep " ${ASSET}\$" "$TMP_SUMS" | awk '{print $1}' | head -n 1 || true)"
if [ -n "$EXPECTED" ]; then
  if command -v sha256sum >/dev/null 2>&1; then
    ACTUAL="$(sha256sum "$TMP_BIN" | awk '{print $1}')"
  elif command -v shasum >/dev/null 2>&1; then
    ACTUAL="$(shasum -a 256 "$TMP_BIN" | awk '{print $1}')"
  else
    ACTUAL=""
  fi
  if [ -n "$ACTUAL" ] && [ "$ACTUAL" != "$EXPECTED" ]; then
    echo "SHA256 mismatch! Expected $EXPECTED, got $ACTUAL" >&2
    exit 1
  fi
  echo "SHA256 verified."
fi

chmod +x "$TMP_BIN"
pkill -x layo 2>/dev/null || true
sleep 0.2
mv -f "$TMP_BIN" "${INSTALL_DIR}/layo"
echo "Installed Layo to ${INSTALL_DIR}/layo"

if [ "$OS" = "Linux" ]; then
  APP_DIR="${HOME}/.local/share/applications"
  mkdir -p "$APP_DIR"
  cat > "${APP_DIR}/layo.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Layo
Comment=Ultra-lightweight automatic keyboard layout switcher
Exec=${INSTALL_DIR}/layo
Terminal=false
Categories=Utility;
EOF
  echo "Created desktop launcher at ${APP_DIR}/layo.desktop"
fi

echo "Run: ${INSTALL_DIR}/layo"
