#!/usr/bin/env bash
# Obras CAD para Mac (Apple Silicon): compila, monta "Obras CAD.app", assina e gera o DMG.
#
#   packaging/obras/mac.sh [--sem-compilar | --so-compilar]
#
# Saída em dist/obras (ou $DIST):
#   ObrasCAD-Mac.dmg    o app e o atalho para Aplicativos, para arrastar
#   Obras CAD.app       o mesmo app, para abrir direto e conferir
#
# O app leva também o cadcraft-cli do Obras CAD (Contents/MacOS/cadcraft-cli), o servidor MCP que
# liga o Claude ao programa (docs/obras/agentes.md).
#
# Assinatura (docs/obras/assinatura.md):
#   sem certificado          ad hoc (codesign --sign -): na primeira abertura o macOS pede confirmação
#                            (Ajustes do Sistema > Privacidade e Segurança > Abrir Mesmo Assim).
#   MACOS_SIGN_IDENTITY      Developer ID Application (packaging/macos/import-cert.sh o importa do
#                            APPLE_CERTIFICATE e preenche esta variável e MACOS_KEYCHAIN).
#   + APPLE_ID, APPLE_PASSWORD (senha de app) e APPLE_TEAM_ID: notarização e staple do .app e do .dmg,
#                            e o Mac abre sem aviso.
#
# --so-compilar só compila (o CI compila sem os segredos e assina num passo à parte).
# O empacotamento do original (packaging/macos/package.sh) continua como veio.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
export DIST="${DIST:-$ROOT/dist/obras}"
# shellcheck source=../env.sh
. "$ROOT/packaging/env.sh"
HERE="$ROOT/packaging/obras"

NOME="Obras CAD"
COMPILAR=1
EMPACOTAR=1
while [[ $# -gt 0 ]]; do
  case "$1" in
    --sem-compilar) COMPILAR=0; shift ;;
    --so-compilar) EMPACOTAR=0; shift ;;
    -h | --help) sed -n '2,19p' "$0"; exit 0 ;;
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

if [[ "$COMPILAR" = 1 ]]; then
  echo "==> compilando $NOME $VERSION para Mac (Apple Silicon)"
  (cd "$ROOT" && CADCRAFT_BUILD_CHANNEL=stable cargo build --release --locked -p cadcraft -p cadcraft-cli)
fi
[[ "$EMPACOTAR" = 1 ]] || exit 0
BIN="$CARGO_TARGET_DIR/release/cadcraft"
CLI="$CARGO_TARGET_DIR/release/cadcraft-cli"
[[ -x "$BIN" ]] || { echo "erro: $BIN não existe; rode sem --sem-compilar" >&2; exit 1; }
[[ -x "$CLI" ]] || { echo "erro: $CLI não existe; rode sem --sem-compilar" >&2; exit 1; }
[[ "$(lipo -archs "$BIN")" = "arm64" ]] || { echo "erro: $BIN não é arm64 ($(lipo -archs "$BIN"))" >&2; exit 1; }

# ---- assinatura -----------------------------------------------------------------------------------
IDENTIDADE="${MACOS_SIGN_IDENTITY:--}"
NOTARIZAR=0
if [[ "$IDENTIDADE" = "-" ]]; then
  warn "Mac: sem certificado (APPLE_CERTIFICATE): assinatura ad hoc, sem notarização"
elif [[ -n "${APPLE_ID:-}" && -n "${APPLE_PASSWORD:-}" && -n "${APPLE_TEAM_ID:-}" ]]; then
  NOTARIZAR=1
else
  warn "Mac: assinado com Developer ID, mas sem APPLE_ID / APPLE_PASSWORD / APPLE_TEAM_ID: sem notarização"
fi
echo "==> $NOME $VERSION para Mac (Apple Silicon); assinatura: $IDENTIDADE; notarização: $NOTARIZAR"

assinar() {
  # Com certificado de verdade, carimbo de tempo da Apple; o ad hoc não tem carimbo.
  local carimbo=(--timestamp)
  [[ "$IDENTIDADE" = "-" ]] && carimbo=(--timestamp=none)
  local chaveiro=()
  [[ -n "${MACOS_KEYCHAIN:-}" ]] && chaveiro=(--keychain "$MACOS_KEYCHAIN")
  codesign --force --sign "$IDENTIDADE" ${chaveiro[@]+"${chaveiro[@]}"} "${carimbo[@]}" "$@"
}

# O stapler busca o tíquete na Apple e às vezes cai a conexão: tenta de novo.
grampear() {
  local tentativa
  for tentativa in 1 2 3 4; do
    xcrun stapler "$1" "$2" && return 0
    [[ "$tentativa" = 4 ]] && break
    echo "stapler $1 falhou (tentativa $tentativa de 4); de novo em $((tentativa * 20)) s" >&2
    sleep $((tentativa * 20))
  done
  echo "erro: stapler $1 $(basename "$2") falhou 4 vezes" >&2
  exit 1
}

notarizar() {
  local arquivo="$1" saida id situacao
  echo "==> notarizando $(basename "$arquivo") (leva alguns minutos)"
  saida="$(xcrun notarytool submit "$arquivo" --apple-id "$APPLE_ID" --password "$APPLE_PASSWORD" \
    --team-id "$APPLE_TEAM_ID" --wait --timeout 1h --output-format json)" || true
  echo "$saida"
  id="$(printf '%s' "$saida" | plutil -extract id raw -o - - 2>/dev/null || true)"
  situacao="$(printf '%s' "$saida" | plutil -extract status raw -o - - 2>/dev/null || true)"
  if [[ "$situacao" != "Accepted" ]]; then
    if [[ -n "$id" ]]; then
      xcrun notarytool log "$id" --apple-id "$APPLE_ID" --password "$APPLE_PASSWORD" --team-id "$APPLE_TEAM_ID" || true
    fi
    echo "erro: a notarização de $(basename "$arquivo") falhou (situação: ${situacao:-desconhecida})" >&2
    exit 1
  fi
}

# ---- Obras CAD.app ------------------------------------------------------------------------------
echo "==> montando $APP"
rm -rf "$WORK"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
# O executável e o ícone têm o nome que o Info.plist dá (CFBundleExecutable, CFBundleIconFile).
cp "$BIN" "$APP/Contents/MacOS/$NOME"
cp "$CLI" "$APP/Contents/MacOS/cadcraft-cli"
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

# De dentro para fora: os executáveis e depois o pacote, com o hardened runtime (exigido na notarização).
assinar --options runtime "$APP/Contents/MacOS/cadcraft-cli"
assinar --options runtime --entitlements "$ROOT/packaging/macos/entitlements.plist" "$APP/Contents/MacOS/$EXE"
assinar --options runtime --entitlements "$ROOT/packaging/macos/entitlements.plist" "$APP"
codesign --verify --strict --deep --verbose=2 "$APP"
"$APP/Contents/MacOS/$EXE" --version
"$APP/Contents/MacOS/cadcraft-cli" --version
if [[ "$NOTARIZAR" = 1 ]]; then
  ditto -c -k --keepParent "$APP" "$WORK/notarizar.zip"
  notarizar "$WORK/notarizar.zip"
  grampear staple "$APP"
  grampear validate "$APP"
  spctl --assess --type execute -vvv "$APP"
fi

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
assinar "$DMG"
codesign --verify --strict --verbose=2 "$DMG"
if [[ "$NOTARIZAR" = 1 ]]; then
  notarizar "$DMG"
  grampear staple "$DMG"
  grampear validate "$DMG"
  spctl --assess --type open --context context:primary-signature -vvv "$DMG"
fi
# O app de dentro do DMG precisa continuar com a assinatura válida (o que o usuário arrasta).
MONTAGEM="$(mktemp -d)"
hdiutil attach -nobrowse -readonly -mountpoint "$MONTAGEM" "$DMG" >/dev/null
codesign --verify --strict --deep --verbose=2 "$MONTAGEM/$NOME.app" || { hdiutil detach "$MONTAGEM" >/dev/null; exit 1; }
hdiutil detach "$MONTAGEM" >/dev/null

rm -rf "$DIST/$NOME.app"
ditto "$APP" "$DIST/$NOME.app"
echo "==> pronto"
ls -lh "$DMG"
