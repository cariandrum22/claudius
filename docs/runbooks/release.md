# Releasing Claudius

1. Prepare a GPG-signed PR updating the version in `Cargo.toml`, `Cargo.lock`
   and `flake.nix`. Move the relevant changelog entries into a dated section.
2. Complete review and merge after required checks pass. Verify the main CI
   and security audit results for the exact commit you intend to release.
3. In a clean checkout of that commit, enter `nix develop` and run
   `just release X.Y.Z` with the package version. This verifies the commit and
   creates and verifies a GPG-signed annotated tag locally.
4. Check the tag target against the tested main commit. Push only that tag with
   `git push origin refs/tags/vX.Y.Z`. Publish the GitHub release from the
   existing tag using the changelog for release notes.
5. Verify the published tag, signature, release notes and installation path.

For a regression, document the impact and recovery steps, including the last
working version. Publish a corrective release if needed. Never move a published tag.
