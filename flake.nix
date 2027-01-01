{
  description = "Claudius - MCP Servers configuration management tool for Claude";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    flake-utils.url = "github:numtide/flake-utils";
    pre-commit-hooks = {
      url = "github:cachix/pre-commit-hooks.nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  # Binary cache configuration for faster builds
  nixConfig = {
    substituters = [
      "https://cache.nixos.org"
      "https://nix-community.cachix.org"
    ];
    trusted-public-keys = [
      "cache.nixos.org-1:6NCHdD59X431o0gWypbMrAURkbJ16ZPMQFGspcDShjY="
      "nix-community.cachix.org-1:mB9FSh9qf2dCimDSUo8Zy7bkq5CX+/rkCWyvRCYg3Fs="
    ];
  };

  outputs =
    {
      self,
      nixpkgs,
      rust-overlay,
      flake-utils,
      pre-commit-hooks,
      ...
    }:
    flake-utils.lib.eachDefaultSystem (
      system:
      let
        overlays = [ (import rust-overlay) ];
        pkgs = import nixpkgs {
          inherit system overlays;
        };

        rustToolchain = pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
        rustPlatform = pkgs.makeRustPlatform {
          cargo = rustToolchain;
          rustc = rustToolchain;
        };

        # The sandbox has no crate registry. The dev shell and CI also run
        # the two checks that compile dependencies (Clippy and rustdoc).
        makeChecks =
          withCargoDeps:
          pre-commit-hooks.lib.${system}.run {
            src = ./.;
            hooks = import ./nix/hooks.nix { inherit pkgs rustToolchain withCargoDeps; };
          };
        gitHooks = makeChecks true;
      in
      {
        checks.pre-commit-check = makeChecks false;
        formatter = pkgs.writeShellScriptBin "format-nix" ''
          set -euo pipefail
          ${pkgs.git}/bin/git ls-files -z -- "$@" |
            ${pkgs.gnugrep}/bin/grep -zE '\.nix$' |
            ${pkgs.findutils}/bin/xargs -0 -r ${pkgs.nixfmt}/bin/nixfmt
        '';

        packages = {
          default = rustPlatform.buildRustPackage {
            pname = "claudius";
            version = "0.4.1";
            src = ./.;

            cargoLock = {
              lockFile = ./Cargo.lock;
              allowBuiltinFetchGit = true;
            };

            # Note: On Darwin, Security and SystemConfiguration frameworks are now
            # provided automatically by the Darwin stdenv (nixpkgs 25.05+).
            # See: https://discourse.nixos.org/t/the-darwin-sdks-have-been-updated/55295
            buildInputs = with pkgs; [
              pkg-config
              openssl
            ];

            nativeBuildInputs = [ pkgs.pkg-config ];

            doCheck = true;

            # Enable test mocking for 1Password CLI in Nix build environment
            preCheck = ''
              export CLAUDIUS_TEST_MOCK_OP=1
            '';

          };
        };

        devShells.default = pkgs.mkShell {
          buildInputs =
            with pkgs;
            [
              rustToolchain
              rust-analyzer
              cargo-watch
              cargo-nextest
              cargo-outdated
              cargo-audit
              cargo-llvm-cov
              cargo-machete
              cargo-deny
              pkg-config
              openssl
              just
              tokei
              ripgrep
              jq
              nil
              # Act for local GitHub Actions testing (per ci-policy-github-actions.md)
              act
            ]
            ++ gitHooks.enabledPackages;

          inherit (gitHooks) shellHook;
        };

        apps.default = flake-utils.lib.mkApp {
          drv = self.packages.${system}.default;
        };
      }
    );
}
