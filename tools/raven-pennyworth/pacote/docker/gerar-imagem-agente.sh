#!/usr/bin/env bash
#
# Makes the image of the agent, rpw-agente:<versao> and rpw-agente:latest, on the machine
# of the docker the server uses, from the RPM of the same version in tools/raven-pennyworth/pacote/rpm/
# (made by pacote/gerar-rpm.sh). The launcher `docker` runs `rpw-agente:latest` unless a job
# names another image.
#
#   tools/raven-pennyworth/pacote/docker/gerar-imagem-agente.sh [docker|podman]
set -euo pipefail
MOTOR="${1:-docker}"
AQUI="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
FERRAMENTA="$(cd "$AQUI/../.." && pwd)"
VERSAO=$(sed -n 's/^version = "\(.*\)"/\1/p' "$FERRAMENTA/Cargo.toml" | head -1)
RPM=$(ls -1 "$FERRAMENTA"/pacote/rpm/rpw-"$VERSAO"-*.rpm 2>/dev/null | tail -1 || true)
if [ -z "$RPM" ]; then
  echo "não há o RPM da $VERSAO em pacote/rpm/: rode pacote/gerar-rpm.sh antes" >&2
  exit 1
fi
CONTEXTO=$(mktemp -d)
trap 'rm -rf "$CONTEXTO"' EXIT
cp "$AQUI/Dockerfile.agente" "$CONTEXTO/Dockerfile"
cp "$RPM" "$CONTEXTO/"
"$MOTOR" build --pull --label "rpw.versao=$VERSAO" \
  -t "rpw-agente:$VERSAO" -t rpw-agente:latest "$CONTEXTO"
"$MOTOR" run --rm --entrypoint sh rpw-agente:latest -c 'rpw-agent --versao && git --version && id -un'
