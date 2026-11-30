#!/usr/bin/env bash
# Obras CAD no navegador: a versão que o Obras serve em /cad/ (apps/cadcraft-web, pelo Trunk).
#
#   packaging/obras/web.sh [--url-publica /cad/]
#
# Saída: dist/web (o site) e dist/obras/ObrasCAD-Web.zip (o conteúdo de dist/web, com o index.html na
# raiz do zip). Precisa: trunk e o alvo wasm32-unknown-unknown do Rust (rustup target add
# wasm32-unknown-unknown); o Trunk baixa sozinho o wasm-bindgen e o wasm-opt (a versão do
# wasm-opt fica fixa no apps/cadcraft-web/Trunk.toml).
#
# Tamanho: o .wasm é compilado para tamanho (opt-level "s", LTO completo, 1 unidade de código,
# só neste build; o programa de mesa continua com o [profile.release] do Cargo.toml) e passa pelo
# wasm-opt -Oz. O build falha se o wasm-opt não rodar ou se o .wasm passar de LIMITE_WASM_MB
# (padrão 35 MB): com o perfil do programa de mesa a v0.21 dava 48 MB.
#
# Confere o que o Obras usa: a página em pt-BR ("Carregando o Obras CAD…") com o ícone novo, e o
# modo hospedado de sempre (`?host=parent` e as mensagens `cadcraft:ready`, `cadcraft:open`,
# `cadcraft:save`, `cadcraft:dirty`, `cadcraft:failed`, que o editor de desenho do Obras troca com o
# iframe).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
export DIST="${DIST:-$ROOT/dist/obras}"
# shellcheck source=../env.sh
. "$ROOT/packaging/env.sh"

URL_PUBLICA="/cad/"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --url-publica) URL_PUBLICA="$2"; shift 2 ;;
    -h | --help) sed -n '2,19p' "$0"; exit 0 ;;
    *) echo "argumento desconhecido: $1" >&2; exit 2 ;;
  esac
done
command -v trunk >/dev/null || { echo "erro: trunk não encontrado (cargo install trunk --locked)" >&2; exit 1; }

SITE="$ROOT/dist/web"
rm -rf "$SITE"
# Perfil de tamanho, só para o .wasm (cada um pode ser trocado pelo ambiente).
export CARGO_PROFILE_RELEASE_OPT_LEVEL="${CARGO_PROFILE_RELEASE_OPT_LEVEL:-s}"
export CARGO_PROFILE_RELEASE_LTO="${CARGO_PROFILE_RELEASE_LTO:-fat}"
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS="${CARGO_PROFILE_RELEASE_CODEGEN_UNITS:-1}"
LIMITE_WASM_MB="${LIMITE_WASM_MB:-35}"
LOG="$CARGO_TARGET_DIR/obras-web-trunk.log"
mkdir -p "$CARGO_TARGET_DIR"
echo "==> Obras CAD $VERSION no navegador, em $URL_PUBLICA (opt-level $CARGO_PROFILE_RELEASE_OPT_LEVEL, LTO $CARGO_PROFILE_RELEASE_LTO)"
# -v: o Trunk só diz no modo detalhado que chamou o wasm-opt (conferido abaixo).
set +e
(cd "$ROOT/apps/cadcraft-web" && trunk -v build --release --public-url "$URL_PUBLICA") 2>&1 | tee "$LOG" | grep -Ev ' (DEBUG|TRACE) '
TRUNK_STATUS="${PIPESTATUS[0]}"
set -e
[[ "$TRUNK_STATUS" = 0 ]] || { echo "erro: o trunk build falhou (log completo: $LOG)" >&2; exit 1; }

erro() {
  echo "erro: $*" >&2
  exit 1
}
INDEX="$SITE/index.html"
[[ -f "$INDEX" ]] || erro "o Trunk não gerou $INDEX"
grep -q '<html lang="pt-BR">' "$INDEX" || erro "o index.html não está em pt-BR"
grep -q 'Carregando o Obras CAD' "$INDEX" || erro "o index.html não diz \"Carregando o Obras CAD…\""
grep -q '<title>Obras CAD</title>' "$INDEX" || erro "o título da página não é Obras CAD"
grep -q "src=\"$URL_PUBLICA\|href=\"$URL_PUBLICA" "$INDEX" || erro "os arquivos do site não estão em $URL_PUBLICA"
# O ícone: o link rel="icon" aponta, dentro de $URL_PUBLICA, um arquivo igual ao assets/obras-cad/icone.svg.
ICONE="$(grep -o '<link[^>]*rel="icon"[^>]*>' "$INDEX" | grep -o 'href="[^"]*"' | head -1 | sed -e 's/^href="//' -e 's/"$//')"
[[ "$ICONE" == "$URL_PUBLICA"* ]] || erro "o ícone da página ($ICONE) não está em $URL_PUBLICA"
cmp -s "$SITE/${ICONE#"$URL_PUBLICA"}" "$ROOT/assets/obras-cad/icone.svg" || erro "o ícone da página não é o assets/obras-cad/icone.svg"
WASM="$(find "$SITE" -maxdepth 1 -name '*.wasm' | head -1)"
[[ -n "$WASM" ]] || erro "o Trunk não gerou o .wasm"
grep -q 'calling wasm-opt' "$LOG" || erro "o Trunk não rodou o wasm-opt (log: $LOG)"
grep -q '"-Oz"' "$LOG" || erro "o wasm-opt não rodou com -Oz (log: $LOG)"
WASM_BYTES="$(wc -c <"$WASM" | tr -d ' ')"
WASM_GZ="$(gzip -9 -c "$WASM" | wc -c | tr -d ' ')"
mb() { awk -v b="$1" 'BEGIN { printf "%.1f MB", b / 1000000 }'; }
echo "==> wasm: $(mb "$WASM_BYTES") ($WASM_BYTES bytes); com gzip -9: $(mb "$WASM_GZ") ($WASM_GZ bytes)"
((WASM_BYTES <= LIMITE_WASM_MB * 1000000)) || erro "o .wasm tem $(mb "$WASM_BYTES"), acima do limite de $LIMITE_WASM_MB MB"

# O modo hospedado que o editor de desenho do Obras usa: o id das mensagens continua "cadcraft" e o
# craft-web-host compilado (o da versão fixada no Cargo.lock) continua reconhecendo ?host=parent e
# montando as mensagens como "<app>:<tipo>" (o compilador desfaz esses textos dentro do .wasm, por
# isso a conferência é no código-fonte que entrou no build).
grep -q 'const APP: &str = "cadcraft";' "$ROOT/apps/cadcraft-web/src/host.rs" || erro "o id das mensagens cadcraft:* mudou"
grep -q 'Host::connect(APP, canvas)' "$ROOT/apps/cadcraft-web/src/host.rs" || erro "o host.rs não liga mais o modo hospedado"
HOST_TOML="$(cd "$ROOT" && cargo metadata --format-version 1 --locked --filter-platform wasm32-unknown-unknown |
  python3 -c 'import json, sys; print(next(p["manifest_path"] for p in json.load(sys.stdin)["packages"] if p["name"] == "craft-web-host"))')"
HOST_SRC="$(dirname "$HOST_TOML")/src/lib.rs"
grep -qF 'pair == "host=parent"' "$HOST_SRC" || erro "o craft-web-host não reconhece mais ?host=parent"
grep -qF 'format!("{app}:{kind}")' "$HOST_SRC" || erro "o craft-web-host mudou o formato das mensagens"
for tipo in ready open save dirty failed; do
  grep -qF "=> \"$tipo\"" "$HOST_SRC" || erro "o craft-web-host não tem mais a mensagem $tipo"
done
echo "==> conferido: pt-BR, ícone, $URL_PUBLICA, ?host=parent e cadcraft:ready/open/save/dirty/failed"

# As licenças e a origem vão junto com o site (o Obras as serve em $URL_PUBLICA).
cp "$ROOT/LICENSE-MIT" "$ROOT/LICENSE-APACHE" "$ROOT/NOTICE" "$ROOT/ATTRIBUTION.md" "$SITE/"
{
  echo "Obras CAD $VERSION, versão do navegador (Trunk --release --public-url $URL_PUBLICA)"
  echo "build: ${OBRAS_BUILD:-local}"
  echo "commit: $(git -C "$ROOT" rev-parse --short HEAD 2>/dev/null || echo desconhecido)"
  echo "Baseado no CADCraft (https://github.com/storytold/cadcraft)."
} >"$SITE/VERSAO"

ZIP="$DIST/ObrasCAD-Web.zip"
mkdir -p "$DIST"
rm -f "$ZIP"
(cd "$SITE" && zip -qr9 "$ZIP" . -x '.trunk-lock' -x '.stage/*')
echo "==> pronto"
ls -lh "$SITE" "$ZIP"
