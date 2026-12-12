#!/bin/sh
# Run a command in the glint dev container. Source is bind-mounted; cargo cache and
# build output live in named volumes, so nothing is written to the host but /src edits.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
exec podman run --rm -i --userns=keep-id --user "$(id -u):$(id -g)" \
  -v "$here":/src:Z -v glint-cargo:/cargo -v glint-target:/target \
  ${GLINT_DEV_NET:+--network=$GLINT_DEV_NET} \
  localhost/glint-dev:latest "$@"
