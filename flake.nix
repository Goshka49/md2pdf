{
  description = "md2pdf: Markdown to PDF converter with an embedded Typst engine";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";

  outputs =
    { self, nixpkgs }:
    let
      inherit (nixpkgs) lib;

      # nixpkgs 26.11 no longer supports x86_64-darwin.
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
      ];
      forAllSystems = f: lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});

      # Only what the build and the tests read, so that editing the README,
      # the docs or the CI does not trigger a rebuild.
      src = lib.fileset.toSource {
        root = ./.;
        fileset = lib.fileset.unions [
          ./Cargo.toml
          ./Cargo.lock
          ./src
          ./assets
          ./templates
          ./examples
          ./tests
        ];
      };

      package =
        {
          lib,
          stdenv,
          rustPlatform,
          installShellFiles,
        }:
        rustPlatform.buildRustPackage {
          pname = "md2pdf";
          inherit ((lib.importTOML ./Cargo.toml).package) version;
          inherit src;

          cargoLock.lockFile = ./Cargo.lock;

          nativeBuildInputs = [ installShellFiles ];
          postInstall = lib.optionalString (stdenv.buildPlatform.canExecute stdenv.hostPlatform) ''
            installShellCompletion --cmd md2pdf \
              --bash <($out/bin/md2pdf --completions bash) \
              --zsh <($out/bin/md2pdf --completions zsh) \
              --fish <($out/bin/md2pdf --completions fish)
          '';

          meta = {
            description = "Markdown to PDF converter with an embedded Typst engine";
            homepage = "https://github.com/Goshka49/md2pdf";
            license = lib.licenses.mit;
            mainProgram = "md2pdf";
            platforms = systems;
          };
        };
    in
    {
      packages = forAllSystems (pkgs: rec {
        md2pdf = pkgs.callPackage package { };
        default = md2pdf;
      });

      apps = forAllSystems (pkgs: {
        default = {
          type = "app";
          program = lib.getExe self.packages.${pkgs.stdenv.hostPlatform.system}.default;
          meta.description = "Convert Markdown to PDF";
        };
      });

      overlays.default = final: _prev: {
        md2pdf = final.callPackage package { };
      };

      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          packages = [
            pkgs.cargo
            pkgs.rustc
            pkgs.clippy
            pkgs.rustfmt
            pkgs.rust-analyzer
          ];
          # Lets rust-analyzer find the standard library sources.
          RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
        };
      });

      checks = forAllSystems (pkgs: {
        inherit (self.packages.${pkgs.stdenv.hostPlatform.system}) md2pdf;
      });

      formatter = forAllSystems (pkgs: pkgs.nixfmt-tree);
    };
}
