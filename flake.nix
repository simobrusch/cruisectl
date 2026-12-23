{
  description = "A terminal UI for Jira stories, GitHub pull requests, pipelines and coding agents in one place";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forEach = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forEach (
        pkgs:
        let
          inherit (pkgs) lib;
          manifest = (lib.importTOML ./Cargo.toml).package;
        in
        {
          default = pkgs.rustPlatform.buildRustPackage {
            pname = manifest.name;
            inherit (manifest) version;
            src = lib.fileset.toSource {
              root = ./.;
              fileset = lib.fileset.unions [
                ./Cargo.lock
                ./Cargo.toml
                ./README.md
                ./src
                ./tests
              ];
            };
            cargoLock.lockFile = ./Cargo.lock;
            # Nixpkgs asks for its own AWS-LC and SQLite. We want the versions
            # that we test.
            preBuild = "unset AWS_LC_SYS_USE_SYSTEM LIBSQLITE3_SYS_USE_PKG_CONFIG";
            # `just check` runs the tests. Many need programs that Nix hides.
            doCheck = false;
            meta = {
              inherit (manifest) description;
              homepage = manifest.repository;
              license = lib.licenses.asl20;
              mainProgram = manifest.name;
              platforms = systems;
            };
          };
        }
      );

      # Everything that `just check` and `just coverage` need.
      devShells = forEach (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [
            bubblewrap
            cargo-deny
            cargo-llvm-cov
            cargo-machete
            cargo-nextest
            git
            gitleaks
            just
            perl
            rustup
            typos
          ];
        };
      });

      formatter = forEach (pkgs: pkgs.nixfmt);
    };
}
