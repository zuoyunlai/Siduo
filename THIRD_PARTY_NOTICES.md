# Third-Party Notices

Siduo itself is licensed under the MIT License; see [LICENSE](LICENSE).

## Bundled agent engine

Release installers bundle a patched build of the goose CLI
(https://github.com/aaif-goose/goose, tag `v1.64.0`) as
`siduo-engine-x86_64-pc-windows-msvc.exe`.

- License: Apache License 2.0
- License text: [licenses/goose-LICENSE](licenses/goose-LICENSE)
- Local patches applied to the upstream source are listed in
  [patches/goose](patches/goose).

## Server-mode agent engine

Server mode (`siduo-serve`, see `docs/server-mode.md`) does **not** use the
patched bundle above. It launches the upstream `goose-acp` binary from the same
project and tag — https://github.com/aaif-goose/goose, tag `v1.64.0`,
release asset `goose-acp-x86_64-unknown-linux-gnu.tar.gz` — downloaded at
deploy time and verified by sha256 before use.

- License: Apache License 2.0
- License text: [licenses/goose-LICENSE](licenses/goose-LICENSE)
- Not redistributed by this repository: the binary is fetched from the upstream
  release page during deployment, and the per-deployment sha256 is recorded in
  the deployment record (not in this file).
- Because it carries none of the local patches in [patches/goose](patches/goose),
  server mode does not inherit workspace trust, command policy, or tool-output
  redaction. See the protection notice in `docs/server-mode.md`.

## Frontend and Rust dependencies

The UI and desktop shell link third-party npm and Rust crates. Release
installers include `licenses/THIRD_PARTY_NOTICES.generated.md`, generated with
`python -I scripts/generate-notices.py` from the npm lockfile and Cargo
metadata, with duplicate license texts collapsed by content hash. Rust 直接依赖包含 `toml`（MIT OR Apache-2.0），条目已包含在生成文件中。
