#!/bin/sh
# A throwaway Docker engine filled with example containers, for screenshots and
# for trying Portreeve without touching real workloads. It runs as one
# container (Docker-in-Docker) on your current engine.
#
#   scripts/demo-engine.sh up      start it and print how to connect
#   scripts/demo-engine.sh down    remove it and everything inside
#
# The demo engine's API listens on 127.0.0.1:23750 without authentication while
# it is up, so take it down when you are done.
set -eu
cd "$(dirname "$0")/demo"
NAME=portreeve-demo
PORT=23750
inner() { docker exec "$NAME" docker "$@"; }

case "${1:-}" in
up)
    docker rm -f "$NAME" >/dev/null 2>&1 || true
    docker run -d --name "$NAME" --privileged -e DOCKER_TLS_CERTDIR= \
        -p "127.0.0.1:$PORT:2375" docker:dind >/dev/null
    printf 'Waiting for the demo engine'
    until inner info >/dev/null 2>&1; do printf '.'; sleep 2; done
    echo
    docker exec "$NAME" mkdir -p /demo
    for f in *.yml; do docker cp "$f" "$NAME:/demo/$f" >/dev/null; done
    for stack in shop monitoring mail legacy; do
        inner compose -f "/demo/$stack.yml" up -d --quiet-pull
    done
    # A project that exists but is not running.
    inner compose -f /demo/legacy.yml stop
    # Two containers outside any project, one of them reachable from the shop.
    inner run -d --name registry -p 5000:5000 -v registry-data:/var/lib/registry registry:2 >/dev/null
    inner run -d --name edge-proxy -p 80:80 -p 443:443 traefik:latest >/dev/null
    inner network connect shop_default edge-proxy
    cat <<MSG

The demo engine is up. Point Portreeve at it with a config such as:

    [general]
    default_engine = "Demo"
    auto_fallback = false

    [[engine]]
    name = "Demo"
    kind = "remote"
    host = "tcp://127.0.0.1:$PORT"

and run:  PORTREEVE_CONFIG=/path/to/that.toml portreeve
MSG
    ;;
down)
    docker rm -f -v "$NAME" >/dev/null 2>&1 && echo "Demo engine removed." || echo "No demo engine running."
    ;;
*)
    echo "usage: $0 up|down" >&2
    exit 2
    ;;
esac
