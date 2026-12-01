#!/usr/bin/env bash
# The real reverse proxies (nginx, Caddy, HAProxy, Traefik, Apache httpd) in front of a server with
# every service on, started from the configurations in docs/reverse-proxy/ (the files the wiki shows).
#
#   build-aux/proxy-tests.sh                  # run them; pulls the container images the first time
#   NET=0 build-aux/proxy-tests.sh            # no network: use only what is already installed or pulled
#   PODMAN_STORE=/big/disk/podman build-aux/proxy-tests.sh   # where the images live (default: ~/.cache/bookx-proxy-tests)
#   ONLY="nginx caddy" build-aux/proxy-tests.sh                # just these
#
# A proxy found on PATH (nginx, caddy, haproxy, traefik, httpd) is run directly, otherwise podman runs it
# in a container with host networking. A proxy that is neither installed nor pullable is reported as
# skipped. The in-process proxy tests (crates/bookx-serve/tests/network_proxy*.rs) need none of this and
# run in `cargo test`; docs/ci-gates.md says which layer runs where.
set -uo pipefail
cd "$(dirname "$(readlink -f "$0")")/.."
STORE=${PODMAN_STORE:-$HOME/.cache/bookx-proxy-tests}
mkdir -p "$STORE/root" "$STORE/run"
PODMAN="podman --root $STORE/root --runroot $STORE/run"
if command -v podman >/dev/null && [ "${NET:-1}" != 0 ]; then
    for img in docker.io/library/nginx:alpine docker.io/library/caddy:2 docker.io/library/haproxy:lts-alpine docker.io/library/traefik:v3; do
        $PODMAN image exists "$img" || $PODMAN pull -q "$img" >/dev/null || echo "proxy-tests: could not pull $img (its tests will be skipped)" >&2
    done
fi
export REAL_PROXIES=1 BOOKX_PODMAN_ROOT=$STORE
filter=()
for n in ${ONLY:-}; do filter+=("$n"); done
exec cargo test -p bookx-serve --test network_real_proxy "${filter[@]}" -- --test-threads="${JOBS:-4}"
