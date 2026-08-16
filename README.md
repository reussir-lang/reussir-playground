# Reussir Playground

Web playground for the [Reussir](https://github.com/reussir-lang/reussir)
programming language.

## How it works

- The editor contains one complete Reussir package: program logic, the
  `#[main]` entry point, and any `#[ffi(import)]` PolyFFI definitions.
- Run mode asks the nightly `rene` package manager to build an executable for
  `wasm32-wasip1`.
- Every playground package depends on the matching `std`; Rene injects its
  bundled `core` package and preserves source roots across both dependencies.
- The server runs `llvm-strip` on the resulting module, returns it as base64,
  and the browser executes it through the bundled WASI shim.
- LLVM IR, WebAssembly assembly, and MLIR views reuse Rene's resolved `rrc`
  command, including package interfaces and PolyFFI library paths.
- Token-reuse sidecars from the user package, `std`, and `core` become hover
  annotations in the editor. Reuse sites link donors to sinks; clicking an
  endpoint jumps across files when necessary.
- User programs are never executed by the server.

The Docker image downloads the self-contained `rrc` and `rene` binaries from
the [Reussir nightly release](https://github.com/reussir-lang/reussir/releases/tag/nightly);
it does not build the compiler from source.

## Requirements

| Tool | Notes |
|---|---|
| Reussir nightly | `rrc` and `rene` from the nightly release |
| Rust toolchain | Nightly toolchain plus `wasm32-wasip1` |
| LLVM | `llvm-strip` must be available |
| Node.js + pnpm | Frontend build toolchain |

The included Nix flake supplies all local development tools, including
Podman, Buildah, rootless-container helpers, Rust with `wasm32-wasip1`, LLVM,
Node.js, pnpm, and bubblewrap:

```bash
nix develop
```

## Setup

The complete local smoke test is one command. It refuses to mix versions: it
resolves the rolling nightly tag, copies `core`/`std` from that exact commit,
downloads the matching binaries, builds both applications, starts the server,
and exercises the source and compile APIs.

```bash
nix develop --command ./scripts/test-local.sh
```

The first compile may take several minutes while Rene bakes its runtime. To
use a Reussir checkout somewhere other than `../reussir`, pass it explicitly:

```bash
nix develop --command ./scripts/test-local.sh /path/to/reussir
```

If the rolling release has not reached the required compiler commit yet, the
command exits with status 75 and reports both revisions instead of combining
new sources with old binaries.

For interactive local use, prepare the same pinned toolchain and generated
`config.local.toml`, then build and run the application:

```bash
nix develop
./scripts/setup-local.sh ../reussir

pnpm --dir frontend install --frozen-lockfile
pnpm --dir frontend build
cargo run --locked -p reussir-playground -- --config config.local.toml
```

Open <http://127.0.0.1:3000>. `config.local.toml`, the downloaded nightly, and
the copied library tree are generated and gitignored.

For frontend development, run `pnpm --dir frontend dev`; Vite proxies
`/api` to the Rust server on port 3000.

For a local container build, stage the sources first, then use either OCI
builder from the flake:

```bash
./scripts/setup-local.sh ../reussir
podman build --build-arg REUSSIR_NIGHTLY_SHA="$(<.reussir-library/.revision)" -t reussir-playground .
# or: buildah bud ...
```

CI checks out the exact commit behind the rolling `nightly` tag and runs the
same copy script, so the browsable sources and Rene's embedded `core` cannot
come from different revisions. The staged `.reussir-library/` directory is
generated and gitignored; library sources are not vendored in this repository.

## Deployment

Deploy the latest published images to the production host:

```bash
ssh root@reussir-playground.zhuyi.fan -p 5261
cd reussir-playground/
docker compose pull && docker compose up -d
```

## Configuration

All configuration lives in `config.toml`.

| Key | Default | Description |
|---|---|---|
| `bind_addr` | `127.0.0.1:3000` | Listen address |
| `compiler.rrc_path` | required | Nightly `rrc` binary |
| `compiler.rene_path` | required | Nightly `rene` binary |
| `compiler.library_dir` | `.reussir-library` | Matching staged `core`/`std` packages |
| `compiler.llvm_strip_path` | required | `llvm-strip` binary |
| `compiler.rustc_path` / `cargo_path` | from `PATH` | Optional absolute Rust toolchain overrides |
| `compiler.build_dir` | `playground-build` | Shared Rene runtime/build cache |
| `compiler.cargo_home` | `<build_dir>/cargo-home` | Writable Cargo cache |
| `compiler.toolchain_ro_paths` | `[]` | Extra toolchain roots exposed read-only in the sandbox |
| `compiler.compile_timeout_secs` | `30` | `rrc`/`llvm-strip` timeout |
| `compiler.build_timeout_secs` | `300` | Rene build timeout, including first runtime bake |
| `sandbox.kind` | `bwrap` | `bwrap`, `landlock`, or `none` |

The bind address can also be overridden:

```bash
reussir-playground --bind 0.0.0.0:8080
```

## API

`POST /api/compile` accepts:

```json
{
  "source": "#[main]\npub fn entry() {}",
  "mode": "run",
  "opt": "size",
  "reuse_across_call": false
}
```

Text modes return `{ "success": true, "output": "...", "annotations": [...] }`.
Run mode returns `{ "success": true, "wasm": "<base64>", "annotations": [...] }`.
`GET /api/sources` returns only the staged `core` and `std` `.rr` files; the
frontend mounts them as read-only Monaco models.

## Sandboxing

Compiler/package-manager processes run through the configured filesystem
sandbox. The shared Rene build directory is writable so it can cache the
embedded runtime and Cargo artifacts; toolchain roots are read-only. The
compiled WebAssembly runs only in the browser's WebAssembly sandbox.
