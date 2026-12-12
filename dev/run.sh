#!/bin/sh
# Run a command in the tinge dev container. Source is bind-mounted; cargo cache and
# build output live in named volumes, so nothing is written to the host but /src edits.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
exec podman run --rm -i --userns=keep-id --user "$(id -u):$(id -g)" \
  -v "$here":/src:Z -v tinge-cargo:/cargo -v tinge-target:/target \
  ${TINGE_DEV_NET:+--network=$TINGE_DEV_NET} \
  localhost/tinge-dev:latest "$@"
