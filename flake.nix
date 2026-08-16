{
  description = "Reussir playground development environment";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  inputs.rust-overlay = {
    url = "github:oxalica/rust-overlay";
    inputs.nixpkgs.follows = "nixpkgs";
  };

  outputs =
    {
      self,
      nixpkgs,
      rust-overlay,
    }:
    let
      supportedSystems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs supportedSystems;
    in
    {
      devShells = forAllSystems (
        system:
        let
          pkgs = import nixpkgs {
            inherit system;
            overlays = [ rust-overlay.overlays.default ];
          };
          # Keep local Rene runtime baking aligned with the container image.
          rustToolchain = pkgs.rust-bin.nightly."2025-12-01".default.override {
            extensions = [
              "clippy"
              "rustfmt"
            ];
            targets = [ "wasm32-wasip1" ];
          };
          nightlyRuntimeLibraries = with pkgs; [
            stdenv.cc.cc
            zlib
            zstd
          ];
        in
        {
          default = pkgs.mkShell {
            packages = with pkgs; [
              # Rootless OCI development and Dockerfile compatibility.
              podman
              buildah
              passt
              patchelf
              slirp4netns
              fuse-overlayfs

              # Server, frontend, and sandbox toolchains.
              rustToolchain
              llvmPackages.llvm
              nodejs_22
              pnpm
              bubblewrap
              pkg-config
              openssl

              # Nightly/source synchronization helpers.
              cacert
              curl
              git
              jq
              nixfmt
              xz
            ];

            # Reussir's release artifacts target conventional Linux paths.
            # setup-local.sh uses these exact values to patch its generated
            # toolchain copy on NixOS; other Linux distributions use the
            # release binaries unchanged.
            NIX_LD = pkgs.lib.fileContents "${pkgs.stdenv.cc}/nix-support/dynamic-linker";
            NIX_LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath nightlyRuntimeLibraries;

            shellHook = ''
              echo "Reussir playground shell: podman, buildah, Rust, LLVM, Node, and pnpm are ready."
              if [[ ! -f .reussir-library/.revision && -d ../reussir/library ]]; then
                echo "Stage matching core/std sources with: ./scripts/copy-reussir-library.sh"
              fi
            '';
          };
        }
      );

      formatter = forAllSystems (system: nixpkgs.legacyPackages.${system}.nixfmt);
    };
}
