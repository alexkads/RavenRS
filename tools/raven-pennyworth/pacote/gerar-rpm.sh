#!/usr/bin/env bash
#
# Makes the RPM of Raven Pennyworth. Runs ON a Fedora with rpm-build and Rust, from a copy of the
# repository:
#
#   tools/raven-pennyworth/pacote/gerar-rpm.sh PAINEL.tar [LANCAMENTO]
#
# PAINEL.tar is the panel for the browser, made where wasm-bindgen is
# (`cargo xtask web raven-pennyworth`, then `COPYFILE_DISABLE=1 tar --no-xattrs -cf painel.tar -C tools/raven-pennyworth/web index.html pkg` on a Mac).
# The release binaries are built waiting for the lock of the machine, with 2 jobs and nice, under
# a limit of memory, so a build never takes the machine down. The .rpm goes to
# tools/raven-pennyworth/pacote/rpm/.
set -euo pipefail
PAINEL="$(realpath "${1:?diga o painel.tar}")"
LANCAMENTO="${2:-1}"
RAIZ="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
FERRAMENTA="$RAIZ/tools/raven-pennyworth"
ALVO="${CARGO_TARGET_DIR:-$HOME/oficina/target/rpw}"
TRAVA="${TRAVA:-$HOME/oficina/.trava-compilacao}"
VERSAO=$(sed -n 's/^version = "\(.*\)"/\1/p' "$FERRAMENTA/Cargo.toml" | head -1)

echo "compilando a $VERSAO (espera a trava, se outra compilação estiver rodando)…"
# shellcheck disable=SC1091
source "$HOME/.cargo/env"
mkdir -p "$(dirname "$TRAVA")"
(
  exec 9>"$TRAVA"
  flock 9
  cd "$RAIZ"
  compilar=(env CARGO_TARGET_DIR="$ALVO" CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0
    nice -n 10 cargo build --release -q --manifest-path tools/raven-pennyworth/Cargo.toml -p rpw -p rpw-agent -p rpw-explicador)
  # Inside a unit of systemd (INVOCATION_ID), the unit already has its limit of memory.
  if [ -n "${INVOCATION_ID:-}" ]; then
    "${compilar[@]}" 9>&-
  else
    systemd-run --user --scope --quiet -p MemoryMax=9G -p MemorySwapMax=2G "${compilar[@]}" 9>&-
  fi
)

TOPO=$(mktemp -d)
trap 'rm -rf "$TOPO"' EXIT
mkdir -p "$TOPO/SOURCES"
cp "$ALVO/release/rpw" "$ALVO/release/rpw-agent" "$ALVO/release/rpw-explicador" \
   "$FERRAMENTA/pacote/rpw.service" "$FERRAMENTA/pacote/rpw.sysusers" \
   "$FERRAMENTA/pacote/agentes-de-outro-usuario.conf" "$FERRAMENTA/README.md" \
   "$FERRAMENTA/pacote/rpw-explicador.socket" "$FERRAMENTA/pacote/rpw-explicador@.service" "$TOPO/SOURCES/"
cp "$PAINEL" "$TOPO/SOURCES/painel.tar"

echo "empacotando…"
rpmbuild -bb --quiet \
  --define "_topdir $TOPO" \
  --define "versao $VERSAO" \
  --define "lancamento $LANCAMENTO" \
  "$FERRAMENTA/pacote/rpw.spec"

mkdir -p "$FERRAMENTA/pacote/rpm"
cp "$TOPO"/RPMS/x86_64/rpw-*"$VERSAO"-*.rpm "$FERRAMENTA/pacote/rpm/"
ls -1 "$FERRAMENTA"/pacote/rpm/rpw-*"$VERSAO"-*.rpm
