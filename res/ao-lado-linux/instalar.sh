#!/usr/bin/env bash
# Instala o Ao Lado só para o seu usuário, sem sudo. Para tirar: ./instalar.sh --remover
set -euo pipefail

aqui="$(cd "$(dirname "$0")" && pwd)"
dados="${XDG_DATA_HOME:-$HOME/.local/share}"
destino="$dados/ao-lado"
atalho="$dados/applications/ao-lado.desktop"
icone="$dados/icons/hicolor/scalable/apps/ao-lado.svg"
icone_png="$dados/icons/hicolor/256x256/apps/ao-lado.png"

if [ "${1:-}" = "--remover" ]; then
  rm -rf "$destino" "$atalho" "$icone" "$icone_png"
  echo "Ao Lado removido. Suas configurações continuam em ~/.config/aolado."
  exit 0
fi

mkdir -p "$destino" "$(dirname "$atalho")" "$(dirname "$icone")" "$(dirname "$icone_png")"
# Ao lado do antigo e depois troca: um erro no meio da cópia não deixa o programa pela metade.
rm -rf "$destino/novo"
cp -r "$aqui/programa" "$destino/novo"
rm -rf "$destino/programa"
mv "$destino/novo" "$destino/programa"
cp "$aqui/LICENCE" "$destino/"
cp "$aqui/ao-lado.svg" "$icone"
cp "$aqui/ao-lado.png" "$icone_png"
cat > "$atalho" <<FIM
[Desktop Entry]
Type=Application
Name=Ao Lado
Comment=Entrar nos computadores da equipe
Exec="$destino/programa/aolado" %u
Icon=ao-lado
Terminal=false
Categories=Network;RemoteAccess;
StartupWMClass=aolado
FIM
update-desktop-database "$dados/applications" 2>/dev/null || true
gtk-update-icon-cache -q "$dados/icons/hicolor" 2>/dev/null || true
echo "Pronto. Procure por Ao Lado no menu."
