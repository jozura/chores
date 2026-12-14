{
  description = "chores: a terminal app for household chores, recipes, a food diary and nutrients";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    flake-utils.url = "github:numtide/flake-utils";
  };

  outputs =
    {
      self,
      nixpkgs,
      flake-utils,
    }:
    flake-utils.lib.eachDefaultSystem (
      system:
      let
        pkgs = import nixpkgs { inherit system; };
        lib = pkgs.lib;
        # For scripts/nutrients_chart.py
        python = pkgs.python3.withPackages (ps: [ ps.matplotlib ]);
        cargoToml = lib.importTOML ./Cargo.toml;

        chores = pkgs.rustPlatform.buildRustPackage {
          pname = "chores";
          version = cargoToml.package.version;
          # Only what the build needs (not zig/, .direnv/, …).
          src = lib.fileset.toSource {
            root = ./.;
            fileset = lib.fileset.unions [
              ./Cargo.toml
              ./Cargo.lock
              ./src
              ./data
              ./scripts
            ];
          };
          cargoLock.lockFile = ./Cargo.lock;
          nativeBuildInputs = [ pkgs.makeWrapper ];
          # Inside the nix build, rusqlite links the system SQLite rather than its bundled copy.
          buildInputs = [ pkgs.sqlite ];

          # Two programs: `chores` (built by cargo) and `chores-nutrients`, which runs the chart
          # script with a Python that has matplotlib, finding this package's `chores` on PATH.
          postInstall = ''
            install -Dm644 scripts/nutrients_chart.py $out/libexec/chores/nutrients_chart.py
            makeWrapper ${python}/bin/python $out/bin/chores-nutrients \
              --add-flags $out/libexec/chores/nutrients_chart.py \
              --prefix PATH : $out/bin
          '';

          meta = {
            description = "Terminal app for household chores, recipes, a food diary and nutrients";
            mainProgram = "chores";
            # The code is MIT; the embedded Fineli data (data/fineli.zip) is CC BY 4.0.
            license = [ lib.licenses.mit lib.licenses.cc-by-40 ];
          };
        };
      in
      {
        packages.default = chores;
        packages.chores = chores;

        apps.default = {
          type = "app";
          program = "${chores}/bin/chores";
        };
        apps.nutrients = {
          type = "app";
          program = "${chores}/bin/chores-nutrients";
        };

        devShells.default = pkgs.mkShell {
          buildInputs = [
            pkgs.zig
            pkgs.cargo
            pkgs.rustc
            pkgs.rustfmt
            pkgs.clippy
            pkgs.rust-analyzer
            python
          ];
        };
      }
    );
}
