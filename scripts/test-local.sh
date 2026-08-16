#!/usr/bin/env bash
set -euo pipefail

repo_root=$(realpath "$(dirname "${BASH_SOURCE[0]}")/..")
source_checkout=${1:-"${repo_root}/../reussir"}
test_port=${PLAYGROUND_TEST_PORT:-$((20000 + RANDOM % 20000))}
if [[ ! "${test_port}" =~ ^[0-9]+$ ]]; then
  echo "PLAYGROUND_TEST_PORT must be an integer from 1024 through 65535" >&2
  exit 2
fi
test_port=$((10#${test_port}))
if (( test_port < 1024 || test_port > 65535 )); then
  echo "PLAYGROUND_TEST_PORT must be an integer from 1024 through 65535" >&2
  exit 2
fi
base_url="http://127.0.0.1:${test_port}"

"${repo_root}/scripts/setup-local.sh" "${source_checkout}"

echo "Building and testing the Rust server..."
cargo test --workspace --locked --manifest-path "${repo_root}/Cargo.toml"
cargo build --locked --manifest-path "${repo_root}/Cargo.toml" -p reussir-playground

echo "Installing and building the frontend..."
pnpm --dir "${repo_root}/frontend" install --frozen-lockfile
pnpm --dir "${repo_root}/frontend" build

server_log=$(mktemp "${TMPDIR:-/tmp}/reussir-playground-server.XXXXXXXX.log")
sources_response=$(mktemp "${TMPDIR:-/tmp}/reussir-playground-sources.XXXXXXXX.json")
frontend_response=$(mktemp "${TMPDIR:-/tmp}/reussir-playground-frontend.XXXXXXXX.html")
compile_request=$(mktemp "${TMPDIR:-/tmp}/reussir-playground-request.XXXXXXXX.json")
compile_response=$(mktemp "${TMPDIR:-/tmp}/reussir-playground-compile.XXXXXXXX.json")
run_request=$(mktemp "${TMPDIR:-/tmp}/reussir-playground-run-request.XXXXXXXX.json")
run_response=$(mktemp "${TMPDIR:-/tmp}/reussir-playground-run.XXXXXXXX.json")
server_pid=
cleanup() {
  if [[ -n "${server_pid}" ]] && kill -0 "${server_pid}" 2>/dev/null; then
    kill "${server_pid}" 2>/dev/null || true
    wait "${server_pid}" 2>/dev/null || true
  fi
  rm -f -- \
    "${server_log}" "${sources_response}" "${frontend_response}" \
    "${compile_request}" "${compile_response}" \
    "${run_request}" "${run_response}"
}
trap cleanup EXIT

echo "Starting the local server on ${base_url}..."
(
  cd "${repo_root}"
  RUST_LOG=info "${repo_root}/target/debug/reussir-playground" \
    --config "${repo_root}/config.local.toml" \
    --bind "127.0.0.1:${test_port}"
) >"${server_log}" 2>&1 &
server_pid=$!

ready=false
for ((attempt = 0; attempt < 120; attempt++)); do
  if curl --fail --silent --show-error --max-time 2 \
    "${base_url}/api/sources" --output "${sources_response}" 2>/dev/null; then
    if kill -0 "${server_pid}" 2>/dev/null; then
      ready=true
      break
    fi
  fi
  if ! kill -0 "${server_pid}" 2>/dev/null; then
    echo "the local server exited before becoming ready:" >&2
    sed -n '1,200p' "${server_log}" >&2
    exit 1
  fi
  sleep 0.25
done
if [[ "${ready}" != true ]]; then
  echo "the local server did not become ready:" >&2
  sed -n '1,200p' "${server_log}" >&2
  exit 1
fi

if ! curl --fail --silent --show-error --max-time 5 \
  "${base_url}/" --output "${frontend_response}" \
  || ! grep -q 'id="root"' "${frontend_response}"; then
  echo "the server did not serve the built frontend at /" >&2
  exit 1
fi

if ! jq --exit-status '
  ([.files[] | select(.package == "core")] | length > 0) and
  ([.files[] | select(.package == "std")] | length > 0)
' "${sources_response}" >/dev/null; then
  echo "GET /api/sources did not expose both core and std:" >&2
  jq . "${sources_response}" >&2
  exit 1
fi

jq -n --rawfile source "${repo_root}/scripts/fixtures/token-reuse-smoke.rr" '{
  source: $source,
  mode: "llvm-ir",
  opt: "none",
  reuse_across_call: false
}' > "${compile_request}"

echo "Compiling the token-reuse smoke program (the first Rene bake can take several minutes)..."
curl --fail --silent --show-error --max-time 900 \
  --header 'Content-Type: application/json' \
  --data-binary "@${compile_request}" \
  "${base_url}/api/compile" \
  --output "${compile_response}"

if ! jq --exit-status '
  .success == true and
  (.output | type == "string" and length > 0) and
  (.annotations | length > 0)
' "${compile_response}" >/dev/null; then
  echo "POST /api/compile failed or returned no token-reuse annotations:" >&2
  jq . "${compile_response}" >&2
  exit 1
fi

if ! jq --exit-status '
  [.annotations[] | (.sources + .sinks)[] | .path] as $paths |
  ($paths | index("main.rr") != null) and
  any($paths[]; startswith("core/src/") or startswith("std/src/"))
' "${compile_response}" >/dev/null; then
  echo "compile annotations did not cover both the main file and a library source:" >&2
  jq '.annotations' "${compile_response}" >&2
  exit 1
fi

jq '.mode = "run"' "${compile_request}" > "${run_request}"
echo "Checking the browser-target WASM build and strip path..."
curl --fail --silent --show-error --max-time 900 \
  --header 'Content-Type: application/json' \
  --data-binary "@${run_request}" \
  "${base_url}/api/compile" \
  --output "${run_response}"
if ! jq --exit-status '
  .success == true and
  (.wasm | type == "string" and startswith("AGFzbQ")) and
  (.annotations | length > 0)
' "${run_response}" >/dev/null; then
  echo "Run mode failed to return stripped WASM and token-reuse annotations:" >&2
  jq . "${run_response}" >&2
  exit 1
fi

source_count=$(jq '.files | length' "${sources_response}")
annotation_count=$(jq '.annotations | length' "${compile_response}")
echo "Local smoke test passed: frontend, text and WASM builds, ${source_count} read-only library files, and ${annotation_count} token-reuse annotations."
