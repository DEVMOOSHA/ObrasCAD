#!/usr/bin/env bash
# Obras CAD para Mac (Apple Silicon): compila, monta "Obras CAD.app", assina ad hoc e gera o DMG.
#
#   packaging/obras/mac.sh [--sem-compilar]
#
# Saída em dist/obras (ou $DIST):
#   ObrasCAD-Mac.dmg    o app e o atalho para Aplicativos, para arrastar
#   Obras CAD.app       o mesmo app, para abrir direto e conferir
#
# Assinatura ad hoc (codesign --sign -), sem notarização: na primeira abertura o macOS pede
# confirmação (Ajustes do Sistema > Privacidade e Segurança > Abrir Mesmo Assim).
#
# O empacotamento do original (packaging/macos/package.sh) continua como veio, para atualizar do
# original sem conflito; este script é o do Obras CAD.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
export DIST="${DIST:-$ROOT/dist/obras}"
# shellcheck source=../env.sh
. "$ROOT/packaging/env.sh"
HERE="$ROOT/packaging/obras"

NOME="Obras CAD"
SEM_COMPILAR=0
while [[ $# -gt 0 ]]; do
  case "$1" in
    --sem-compilar) SEM_COMPILAR=1; shift ;;
    -h | --help) sed -n '2,15p' "$0"; exit 0 ;;
    *) echo "argumento desconhecido: $1" >&2; exit 2 ;;
  esac
done
[[ "$(uname -s)" = "Darwin" && "$(uname -m)" = "arm64" ]] || { echo "erro: rode num Mac com Apple Silicon" >&2; exit 1; }

# Igual ao LSMinimumSystemVersion do Info.plist.in.
export MACOSX_DEPLOYMENT_TARGET=11.0
SHORT_VERSION="${VERSION%%-*}"
WORK="$CARGO_TARGET_DIR/obras-mac"
APP="$WORK/$NOME.app"
DMG="$DIST/ObrasCAD-Mac.dmg"

echo "==> $NOME $VERSION para Mac (Apple Silicon)"
if [[ "$SEM_COMPILAR" = 0 ]]; then
  (cd "$ROOT" && CADCRAFT_BUILD_CHANNEL=stable cargo build --release --locked -p cadcraft)
fi
BIN="$CARGO_TARGET_DIR/release/cadcraft"
[[ -x "$BIN" ]] || { echo "erro: $BIN não existe; rode sem --sem-compilar" >&2; exit 1; }
[[ "$(lipo -archs "$BIN")" = "arm64" ]] || { echo "erro: $BIN não é arm64 ($(lipo -archs "$BIN"))" >&2; exit 1; }

# ---- Obras CAD.app ------------------------------------------------------------------------------
echo "==> montando $APP"
rm -rf "$WORK"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
# O executável e o ícone têm o nome que o Info.plist dá (CFBundleExecutable, CFBundleIconFile).
cp "$BIN" "$APP/Contents/MacOS/$NOME"
cp "$ROOT/assets/app-icon/cadcraft.icns" "$APP/Contents/Resources/$NOME.icns"
cp "$ROOT/LICENSE-MIT" "$ROOT/LICENSE-APACHE" "$ROOT/NOTICE" "$ROOT/ATTRIBUTION.md" "$APP/Contents/Resources/"
copy_font_licences "$APP/Contents/Resources"
sed -e "s/@VERSION@/$VERSION/g" -e "s/@SHORT_VERSION@/$SHORT_VERSION/g" \
  -e "s/@BUILD_SHA@/${CADCRAFT_BUILD_SHA:-unknown}/g" \
  "$HERE/Info.plist.in" >"$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist"
printf 'APPL????' >"$APP/Contents/PkgInfo"

# O defeito da camada antiga: o Info.plist dizia "Obras CAD" e o executável se chamava CADCraft, e
# o app não abria. Aqui o nome vem do próprio Info.plist e precisa existir no pacote.
EXE="$(plutil -extract CFBundleExecutable raw -o - "$APP/Contents/Info.plist")"
ICON="$(plutil -extract CFBundleIconFile raw -o - "$APP/Contents/Info.plist")"
[[ -x "$APP/Contents/MacOS/$EXE" ]] || { echo "erro: o Info.plist aponta Contents/MacOS/$EXE, que não existe" >&2; exit 1; }
[[ -f "$APP/Contents/Resources/$ICON.icns" ]] || { echo "erro: o Info.plist aponta Resources/$ICON.icns, que não existe" >&2; exit 1; }

# Assinatura ad hoc, de dentro para fora: o executável e depois o pacote.
codesign --force --sign - --timestamp=none --options runtime --entitlements "$ROOT/packaging/macos/entitlements.plist" "$APP/Contents/MacOS/$EXE"
codesign --force --sign - --timestamp=none --options runtime --entitlements "$ROOT/packaging/macos/entitlements.plist" "$APP"
codesign --verify --strict --deep --verbose=2 "$APP"
"$APP/Contents/MacOS/$EXE" --version

# ---- DMG ----------------------------------------------------------------------------------------
# Sem o fundo e a arrumação do DMG do original (packaging/macos/dmg), que mostram o ícone do
# CADCraft: a janela do Finder abre com o app e o atalho para Aplicativos.
echo "==> gerando $DMG"
STAGE="$WORK/dmg"
mkdir -p "$STAGE"
ditto "$APP" "$STAGE/$NOME.app"
ln -s /Applications "$STAGE/Applications"
rm -f "$DMG"
# `create -srcfolder`, não o `makehybrid` do original: o makehybrid grava informação do Finder
# (com.apple.FinderInfo) em arquivos de dentro do app, e o macOS passa a recusar a assinatura dele
# ("app danificado", sem a opção de abrir mesmo assim). Nas máquinas do GitHub o `create` às vezes
# falha com "Resource busy": tenta de novo.
for tentativa in 1 2 3 4; do
  hdiutil create -volname "$NOME" -srcfolder "$STAGE" -fs HFS+ -format UDZO -imagekey zlib-level=9 -ov "$DMG" && break
  [[ "$tentativa" = 4 ]] && { echo "erro: hdiutil create falhou 4 vezes" >&2; exit 1; }
  echo "hdiutil create falhou (tentativa $tentativa de 4); de novo em $((tentativa * 15)) s" >&2
  sleep $((tentativa * 15))
done
codesign --force --sign - --timestamp=none "$DMG"
codesign --verify --strict --verbose=2 "$DMG"
# O app de dentro do DMG precisa continuar com a assinatura válida (o que o usuário arrasta).
MONTAGEM="$(mktemp -d)"
hdiutil attach -nobrowse -readonly -mountpoint "$MONTAGEM" "$DMG" >/dev/null
codesign --verify --strict --deep --verbose=2 "$MONTAGEM/$NOME.app" || { hdiutil detach "$MONTAGEM" >/dev/null; exit 1; }
hdiutil detach "$MONTAGEM" >/dev/null

rm -rf "$DIST/$NOME.app"
ditto "$APP" "$DIST/$NOME.app"
echo "==> pronto"
ls -lh "$DMG"
