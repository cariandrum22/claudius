{
  pkgs,
  rustToolchain,
  withCargoDeps,
}:
let
  mkHook = name: entry: {
    enable = true;
    inherit name entry;
    pass_filenames = false;
  };
  mkHookWithStages =
    name: entry: stages:
    (mkHook name entry) // { inherit stages; };

  # Git can invoke the hooks outside nix develop. Always use the locked tools.
  run =
    name: tools: command:
    toString (
      pkgs.writeShellScript (builtins.replaceStrings [ " " ] [ "-" ] name) ''
        set -euo pipefail
        export PATH=${pkgs.lib.makeBinPath tools}:"$PATH"
        exec ${command} "$@"
      ''
    );
  rustHook =
    name: command:
    (mkHook name (run name [ rustToolchain pkgs.bash pkgs.jq pkgs.taplo ] command))
    // {
      files = "(^|/)(Cargo\\.(toml|lock)|rust-toolchain\\.toml|.*\\.rs|\\.cargo/config\\.toml|\\.?(rustfmt|clippy)\\.toml)$";
    };
  messageHook =
    stage: mode:
    (mkHookWithStages "Commitlint (${stage})" (run "commitlint-${stage}" [
      pkgs.commitlint
      pkgs.git
      pkgs.bash
    ] "bash scripts/commitlint.sh ${mode}") [ stage ])
    // {
      package = pkgs.commitlint;
      always_run = true;
      pass_filenames = stage == "commit-msg";
    };
  schema =
    name: files:
    (mkHook "Validate ${name}" "${pkgs.check-jsonschema}/bin/check-jsonschema --builtin-schema vendor.${name}")
    // {
      inherit files;
      package = pkgs.check-jsonschema;
      pass_filenames = true;
    };
in
{
  commitlint = messageHook "commit-msg" "message";
  commitlint-pre-push = messageHook "pre-push" "pre-push";
  cargo-fmt-check = rustHook "Rust formatting" "bash scripts/cargo-fmt-check.sh";
  workspace-lints-check = rustHook "Workspace lint inheritance" "bash scripts/workspace-lints-check.sh";
  cargo-clippy-strict = rustHook "Clippy" "cargo lint" // {
    enable = withCargoDeps;
  };
  cargo-doc =
    rustHook "Rustdoc" "env RUSTDOCFLAGS=-Dwarnings cargo doc --workspace --all-features --locked --no-deps"
    // {
      enable = withCargoDeps;
    };

  # CLI prompts and dry-run output live in the excluded modules.
  debug-statements = {
    enable = true;
    name = "Check for debug output";
    files = "^src/.*\\.rs$";
    excludes = [ "^src/(main|validation|merge|sync_operations|bootstrap)\\.rs$" ];
    entry = toString (
      pkgs.writeShellScript "check-debug" ''
        ${pkgs.ripgrep}/bin/rg -n '(e?print(ln)?|dbg)!' "$@"
        test "$?" -eq 1
      ''
    );
  };

  shellcheck.enable = true;
  shfmt = {
    enable = true;
    entry = "${pkgs.shfmt}/bin/shfmt -d -i 4";
  };
  nixfmt = {
    enable = true;
    entry = "${pkgs.nixfmt}/bin/nixfmt --check";
  };
  deadnix = {
    enable = true;
    entry = "${pkgs.deadnix}/bin/deadnix --fail";
  };
  statix = {
    enable = true;
    entry = "${pkgs.statix}/bin/statix check";
    pass_filenames = false;
  };
  just-fmt-check = mkHook "Just formatting" "${pkgs.just}/bin/just meta-check";
  just-evaluate = mkHook "Just syntax" "${pkgs.just}/bin/just meta-evaluate";

  actionlint = {
    enable = true;
    entry = run "actionlint" [ pkgs.shellcheck pkgs.actionlint ] "actionlint";
  };
  workflows = schema "github-workflows" "^\\.github/workflows/.*\\.ya?ml$";
  issue-forms = schema "github-issue-forms" "^\\.github/ISSUE_TEMPLATE/.*\\.ya?ml$";
  dependabot = schema "dependabot" "^\\.github/dependabot\\.ya?ml$";
  prettier-check = {
    enable = true;
    package = pkgs.prettier;
    entry = "${pkgs.prettier}/bin/prettier --check";
    files = "\\.(md|ya?ml|json|cjs)$";
  };
  taplo-check = {
    enable = true;
    package = pkgs.taplo;
    entry = "${pkgs.taplo}/bin/taplo fmt --check";
    types = [ "toml" ];
  };
  markdownlint = {
    enable = true;
    entry = "${pkgs.markdownlint-cli}/bin/markdownlint";
  };
  typos = {
    enable = true;
    entry = "${pkgs.typos}/bin/typos --force-exclude";
  };

  editorconfig-checker.enable = true;
  mixed-line-endings = {
    enable = true;
    args = [ "--fix=no" ];
  };
  check-added-large-files = {
    enable = true;
    args = [
      "--enforce-all"
      "--maxkb=500"
    ];
  };
  check-merge-conflicts = {
    enable = true;
    args = [ "--assume-in-merge" ];
  };
  check-case-conflicts.enable = true;
  check-executables-have-shebangs.enable = true;
  check-shebang-scripts-are-executable = {
    enable = true;
    # Rust inner attributes start with #![...].
    excludes = [ "\\.rs$" ];
  };
  check-symlinks.enable = true;
  forbid-new-submodules.enable = true;
  check-json.enable = true;
  check-toml.enable = true;
  check-yaml.enable = true;
}
