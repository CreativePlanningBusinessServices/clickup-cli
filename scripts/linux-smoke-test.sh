#!/usr/bin/env bash
# Runs a Linux release binary in clean containers. Alpine has no glibc and Debian has no musl
# loader, so passing in both shows the binary depends on neither. Then checks that credentials
# outlive the container that saved them.
#
# Usage: scripts/linux-smoke-test.sh <path-to-binary>
set -euo pipefail

binary=$(realpath "$1")
name=$(basename "$binary")

for image in alpine:3 debian:stable-slim; do
  echo "== $image: $name --version"
  docker run --rm --network none -v "$binary:/usr/local/bin/$name:ro" "$image" "$name" --version
done

# Each `run` is a new container; only the home directory is shared between them.
home=$(mktemp -d)
run() {
  docker run --rm -i --network host --user "$(id -u):$(id -g)" -e HOME=/home/agent \
    -e CLICKUP_CLI_SECRET_STORE="${secret_store-file}" -e CLICKUP_API_BASE=http://127.0.0.1:18080 \
    -v "$home:/home/agent" -v "$binary:/usr/local/bin/$name:ro" debian:stable-slim "$name" "$@"
}

python3 - <<'PYTHON' &
# A ClickUp stand-in that only knows one token.
import http.server, json

class ClickUp(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        known = self.headers["Authorization"] == "pk_dummy"
        body = {"user": {"id": 1, "username": "smoke"}, "teams": [{"id": "9001", "name": "Smoke"}]}
        self.send_response(200 if known else 401)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(body if known else {"err": "unknown token"}).encode())

http.server.HTTPServer(("127.0.0.1", 18080), ClickUp).serve_forever()
PYTHON
mock_pid=$!
trap 'kill "$mock_pid"' EXIT
for _ in $(seq 1 20); do
  (exec 3<>/dev/tcp/127.0.0.1/18080) 2>/dev/null && break
  sleep 0.5
done

echo "== without a secret store, adding an account is refused instead of losing the credentials"
if echo dummy-secret | secret_store='' run account add smoke --token-stdin 2>"$home/refused"; then
  echo "accepted credentials it cannot keep" >&2
  exit 1
fi
grep _SECRET_STORE=file "$home/refused"

echo "== a token piped to one container is used by the next"
echo pk_dummy | run account add smoke --token-stdin
run account test | grep '"ok":true'

if find "$home/.config/$name/secrets" -type f ! -perm 600 | grep .; then
  echo "secrets are readable by other users" >&2
  exit 1
fi
