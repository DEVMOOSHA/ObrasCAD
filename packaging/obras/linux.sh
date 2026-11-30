#!/usr/bin/env bash
# Obras CAD para Linux (x86_64): o AppImage, pelo empacotamento do próprio repositório
# (packaging/linux/package.sh e o appimagetool), com nome fixo, e a conferência dele.
#
#   packaging/obras/linux.sh [--sem-compilar]
#
# Saída em dist/obras (ou $DIST): ObrasCAD-Linux.AppImage. Roda em qualquer distribuição com a glibc
# do Ubuntu 22.04 ou mais nova (o CI compila no 22.04). Sem atualização embutida: o aviso de versão
# nova vem do próprio Obras. `ObrasCAD-Linux.AppImage cli …` roda o cadcraft-cli do Obras CAD, o
# servidor MCP que liga o Claude ao programa (docs/obras/agentes.md).
#
# Precisa: cargo, curl (o package.sh baixa o appimagetool se faltar) e, para conferir os arquivos,
# desktop-file-validate e appstreamcli (opcionais).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
export DIST="${DIST:-$ROOT/dist/obras}"
# shellcheck source=../env.sh
. "$ROOT/packaging/env.sh"

ARGS=(--formats appimage)
case "${1:-}" in
  --sem-compilar) ARGS+=(--skip-build) ;;
  "") ;;
  -h | --help) sed -n '2,12p' "$0"; exit 0 ;;
  *) echo "argumento desconhecido: $1" >&2; exit 2 ;;
esac
[[ "$(uname -s)" = "Linux" && "$(uname -m)" = "x86_64" ]] || { echo "erro: rode num Linux x86_64" >&2; exit 1; }

CADCRAFT_BUILD_CHANNEL=stable APPIMAGE_UPDATE_INFO="" APPIMAGE_CLI=1 "$ROOT/packaging/linux/package.sh" "${ARGS[@]}"
GERADO="$DIST/cadcraft-$VERSION-linux-x86_64.AppImage"
SAIDA="$DIST/ObrasCAD-Linux.AppImage"
[[ -f "$GERADO" ]] || { echo "erro: o package.sh não gerou $GERADO" >&2; exit 1; }
mv -f "$GERADO" "$SAIDA"
chmod +x "$SAIDA"

# Conferência: extrai o AppImage (sem FUSE) e roda o programa de dentro com --version.
echo "==> conferindo $SAIDA"
TESTE="$(mktemp -d)"
trap 'rm -rf "$TESTE"' EXIT
(cd "$TESTE" && "$SAIDA" --appimage-extract >/dev/null)
DENTRO="$TESTE/squashfs-root"
"$DENTRO/usr/bin/cadcraft" --version
"$DENTRO/AppRun" --version
"$DENTRO/AppRun" cli --version
for f in "$DENTRO/br.eng.obras.cad.desktop" "$DENTRO/usr/share/applications/br.eng.obras.cad.desktop" \
  "$DENTRO/usr/share/metainfo/br.eng.obras.cad.metainfo.xml" "$DENTRO/usr/share/icons/hicolor/256x256/apps/br.eng.obras.cad.png"; do
  [[ -f "$f" ]] || { echo "erro: falta ${f#"$DENTRO"/} no AppImage" >&2; exit 1; }
done
grep -qx "Name=Obras CAD" "$DENTRO/br.eng.obras.cad.desktop" || { echo "erro: o atalho não se chama Obras CAD" >&2; exit 1; }
echo "==> pronto"
ls -lh "$SAIDA"
