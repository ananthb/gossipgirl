{
  description = "Self-hostable newsletter and AI digest studio for Cloudflare Workers";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { self, nixpkgs, flake-utils, rust-overlay }:
    flake-utils.lib.eachDefaultSystem (system:
      let
        overlays = [ (import rust-overlay) ];
        pkgs = import nixpkgs { inherit system overlays; };
        rustToolchain = pkgs.rust-bin.stable.latest.minimal.override {
          extensions = [ "clippy" "rustfmt" ];
          targets = [ "wasm32-unknown-unknown" ];
        };
      in
      {
        devShells.default = pkgs.mkShell {
          buildInputs = with pkgs; [
            rustToolchain
            wrangler
            worker-build
            wasm-pack
            binaryen
            elmPackages.elm
            elmPackages.elm-format
            elmPackages.elm-test
            nodejs_22
          ];
          shellHook = ''
            if [ -z "''${CI:-}" ]; then
              export CARGO_TARGET_DIR="''${XDG_CACHE_HOME:-$HOME/.cache}/cargo-target/gossipgirl"
            fi
            echo "gossipgirl dev environment"
            echo "  npm run build:frontend - Compile Elm frontend to public/app.js"
            echo "  npm run build:worker   - Build frontend + Rust Worker wasm"
            echo "  cargo test --lib       - Run Rust unit tests"
            echo "  wrangler dev           - Start local Worker dev server"
          '';
        };
      }
    );
}
