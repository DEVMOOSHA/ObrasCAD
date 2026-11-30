#!/usr/bin/env bash
# Obras CAD: refaz TODOS os ícones do app a partir de um SVG (Mac, Windows, Linux e web).
#
#   packaging/obras/icones.sh caminho/do/icone.svg
#
# Só no Mac. Usa o que já vem nele: o Chrome sem janela (desenha o SVG em fundo transparente),
# o sips (reduz os tamanhos) e o iconutil (.icns). O .ico do Windows sai do `cargo xtask ico`, que
# já existe no repositório. O SVG deve ser quadrado (viewBox de mesma largura e altura).
#
# Arquivos que o script escreve (os nomes são os do original, para o código e os pacotes não
# mudarem):
#   assets/obras-cad/icone.svg                           o próprio SVG: a fonte única do ícone, que o web usa
#                                                        como ícone da aba
#   assets/app-icon/cadcraft-1024.png                    a matriz em 1024 px
#   assets/app-icon/cadcraft-256.png, cadcraft-64.png    janela e Sobre no Linux
#   assets/app-icon/hicolor/<N>x<N>/apps/ai.storyteller.cadcraft.png   16 a 512 px (Linux; o de
#                                                        128 px também vai dentro do programa)
#   assets/app-icon/cadcraft-macos-512.png               a versão com a margem do Mac
#   assets/app-icon/cadcraft.icns                        o ícone do app no Mac
#   assets/app-icon/cadcraft.ico                         o ícone do .exe e do instalador do Windows
#
# Depois de rodar: confira o ícone em 16 px, compile de novo (o .ico e o PNG de 128 px vão para
# dentro do programa) e faça o commit dos arquivos acima.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
APP_ICON="$ROOT/assets/app-icon"
WEB="$ROOT/assets/obras-cad"
ID="ai.storyteller.cadcraft"
CHROME="${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}"

SVG="${1:-}"
if [[ -z "$SVG" || "$SVG" = "-h" || "$SVG" = "--help" ]]; then
  sed -n '2,23p' "$0"
  exit 2
fi
[[ -f "$SVG" ]] || { echo "erro: não achei o arquivo $SVG" >&2; exit 1; }
grep -qi "<svg" "$SVG" || { echo "erro: $SVG não parece um SVG" >&2; exit 1; }
SVG="$(cd "$(dirname "$SVG")" && pwd)/$(basename "$SVG")"
command -v sips >/dev/null || { echo "erro: sips não encontrado (o script é só para Mac)" >&2; exit 1; }
command -v iconutil >/dev/null || { echo "erro: iconutil não encontrado (o script é só para Mac)" >&2; exit 1; }
[[ -x "$CHROME" ]] || { echo "erro: Google Chrome não encontrado em $CHROME (ou aponte CHROME=...)" >&2; exit 1; }

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
cp "$SVG" "$TMP/icone.svg"

# Desenha o SVG num quadrado de `tela` px, com o ícone ocupando `lado` px no centro, em fundo
# transparente. O Chrome roda com um perfil temporário, sem mexer no Chrome aberto.
desenhar() {
  local tela="$1" lado="$2" saida="$3"
  local margem=$(((tela - lado) / 2))
  cat >"$TMP/icone.html" <<EOF
<!DOCTYPE html>
<html><head><meta charset="utf-8"><style>
  html, body { margin: 0; padding: 0; background: transparent; overflow: hidden; }
  img { position: absolute; left: ${margem}px; top: ${margem}px; width: ${lado}px; height: ${lado}px; }
</style></head><body><img src="icone.svg"></body></html>
EOF
  rm -f "$saida"
  "$CHROME" --headless=new --disable-gpu --hide-scrollbars --no-first-run --no-default-browser-check \
    --user-data-dir="$TMP/chrome" --force-device-scale-factor=1 --default-background-color=00000000 \
    --window-size="$tela,$tela" --screenshot="$saida" "file://$TMP/icone.html" >/dev/null 2>&1 || true
  [[ -s "$saida" ]] || { echo "erro: o Chrome não desenhou $saida" >&2; exit 1; }
  local largura altura
  largura="$(sips -g pixelWidth "$saida" | awk '/pixelWidth/ { print $2 }')"
  altura="$(sips -g pixelHeight "$saida" | awk '/pixelHeight/ { print $2 }')"
  [[ "$largura" = "$tela" && "$altura" = "$tela" ]] || {
    echo "erro: o Chrome desenhou ${largura}x${altura}, esperado ${tela}x${tela}" >&2
    exit 1
  }
  sips -g hasAlpha "$saida" | grep -q "yes" || { echo "erro: $saida saiu sem transparência" >&2; exit 1; }
}

reduzir() {
  local origem="$1" lado="$2" saida="$3"
  sips -s format png -z "$lado" "$lado" "$origem" --out "$saida" >/dev/null
}

echo "==> desenhando $SVG"
# Windows, Linux e web: o desenho ocupa o quadrado todo (a margem é a do próprio SVG).
desenhar 1024 1024 "$TMP/matriz.png"
# Mac: a grade da Apple deixa o ícone com 824 de 1024 px, centrado.
desenhar 1024 824 "$TMP/matriz-mac.png"

mkdir -p "$APP_ICON" "$WEB"
if [[ "$SVG" != "$WEB/icone.svg" ]]; then
  cp "$SVG" "$WEB/icone.svg"
fi
cp "$TMP/matriz.png" "$APP_ICON/cadcraft-1024.png"
reduzir "$TMP/matriz.png" 256 "$APP_ICON/cadcraft-256.png"
reduzir "$TMP/matriz.png" 64 "$APP_ICON/cadcraft-64.png"
for s in 16 24 32 48 64 128 256 512; do
  mkdir -p "$APP_ICON/hicolor/${s}x${s}/apps"
  reduzir "$TMP/matriz.png" "$s" "$APP_ICON/hicolor/${s}x${s}/apps/$ID.png"
done
reduzir "$TMP/matriz-mac.png" 512 "$APP_ICON/cadcraft-macos-512.png"

echo "==> cadcraft.ico (Windows)"
ICO=()
for s in 16 20 24 32 40 48 64 128 256; do
  reduzir "$TMP/matriz.png" "$s" "$TMP/ico-$s.png"
  ICO+=("$TMP/ico-$s.png")
done
(cd "$ROOT" && cargo run -q -p xtask -- ico "$APP_ICON/cadcraft.ico" "${ICO[@]}")

echo "==> cadcraft.icns (Mac)"
SET="$TMP/cadcraft.iconset"
mkdir -p "$SET"
for s in 16 32 128 256 512; do
  reduzir "$TMP/matriz-mac.png" "$s" "$SET/icon_${s}x${s}.png"
  reduzir "$TMP/matriz-mac.png" $((s * 2)) "$SET/icon_${s}x${s}@2x.png"
done
iconutil -c icns -o "$APP_ICON/cadcraft.icns" "$SET"

echo "==> pronto. Arquivos novos:"
(cd "$ROOT" && ls -l assets/obras-cad/icone.svg assets/app-icon/cadcraft-1024.png assets/app-icon/cadcraft-256.png \
  assets/app-icon/cadcraft-64.png assets/app-icon/cadcraft-macos-512.png assets/app-icon/cadcraft.ico \
  assets/app-icon/cadcraft.icns assets/app-icon/hicolor/*/apps/$ID.png)
