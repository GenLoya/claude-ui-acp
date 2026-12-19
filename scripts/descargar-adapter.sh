#!/usr/bin/env bash
# Descarga el adapter ACP de Claude Code (Linux x64), verifica su SHA-256 y lo extrae.
set -euo pipefail

VERSION="v0.118.1"
FILE="claude-agent-acp-linux-x64.tar.gz"
SHA="803c87cf98d0b4e2b2ac14bf7d29b8c95618df77f6be6bf6b6d1170ec6b568d3"
URL="https://github.com/agentclientprotocol/claude-agent-acp/releases/download/$VERSION/$FILE"
DEST="$HOME/.local/share/claude-agent-acp/$VERSION"

mkdir -p "$DEST"
cd "$DEST"

check() { echo "$SHA  $FILE" | sha256sum -c --status 2>/dev/null; }

if [[ -f "$FILE" ]] && check; then
  echo "Ya estaba descargado."
else
  echo "Descargando $FILE (~209 MB)..."
  # -C - reanuda la descarga si se cortó
  curl -L --fail --retry 3 -C - --progress-bar -o "$FILE" "$URL"
fi

if ! check; then
  echo "ERROR: el SHA-256 no coincide. Borra $DEST/$FILE y reintenta." >&2
  exit 1
fi
echo "SHA-256 correcto."

echo "Extrayendo..."
mkdir -p bin
tar xzf "$FILE" -C bin

echo "Listo. Contenido de $DEST/bin:"
find "$DEST/bin" -maxdepth 2
