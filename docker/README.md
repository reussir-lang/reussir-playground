# Docker image

The root `Dockerfile` downloads the matching Linux artifact from the public
Reussir `nightly` release, then builds only the playground server and frontend.
Before building, stage the `core` and `std` sources from the same Reussir
revision; the runtime image serves them read-only and Rene uses `std` as a path
dependency:

```bash
./scripts/setup-local.sh ../reussir
```

The image build rejects nightlies that predate structured token-reuse reports.
It supports `linux/amd64` and `linux/arm64`.

```bash
docker build -t reussir-playground .
docker run --rm -p 3000:3000 reussir-playground
```

The runtime image uses Landlock, keeps Rene/Cargo caches under
`/var/lib/reussir-playground`, and strips each generated WASM module before it
is returned to the browser.
