#!/usr/bin/env bash
# Obras CAD no navegador: a versão que o Obras serve em /cad/ (apps/cadcraft-web, pelo Trunk).
#
#   packaging/obras/web.sh [--url-publica /cad/]
#
# Saída: dist/web (o site) e dist/obras/ObrasCAD-Web.zip (o conteúdo de dist/web, com o index.html na
# raiz do zip). Precisa: trunk e o alvo wasm32-unknown-unknown do Rust (rustup target add
# wasm32-unknown-unknown); o Trunk baixa sozinho o wasm-bindgen e o wasm-opt.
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
    -h | --help) sed -n '2,13p' "$0"; exit 0 ;;
    *) echo "argumento desconhecido: $1" >&2; exit 2 ;;
  esac
done
command -v trunk >/dev/null || { echo "erro: trunk não encontrado (cargo install trunk --locked)" >&2; exit 1; }

SITE="$ROOT/dist/web"
rm -rf "$SITE"
echo "==> Obras CAD $VERSION no navegador, em $URL_PUBLICA"
(cd "$ROOT/apps/cadcraft-web" && trunk build --release --public-url "$URL_PUBLICA")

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
