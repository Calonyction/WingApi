# Contributing to WingApi

Please read the [code of conduct](CODE_OF_CONDUCT.md). For sensitive reports, follow [Security and privacy](SECURITY.md).

## Build from source

Install [rustup](https://rustup.rs/) and Git. The repository selects the toolchain in [rust-toolchain.toml](rust-toolchain.toml).

| System | Prerequisites | Build a package |
| --- | --- | --- |
| macOS | Python 3 and Xcode Command Line Tools | `./scripts/build-macos.sh` |
| Windows | Python 3, MSVC C++ build tools and LLVM (`clang-cl` on PATH). Inno Setup 6 on PATH enables an x64 installer. | `python scripts/build-desktop.py` |
| Linux GNU | Python 3, C/C++ build tools and [desktop libraries](.github/workflows/desktop.yml). Install `dpkg-deb` to build a Debian package. | `python3 scripts/build-desktop.py` |

Outputs go to `target/`. On macOS use `open target/WingApi.app`. Windows and Linux archives contain the desktop app and CLI. Keep the two executables together.

Use the packaging scripts above for distribution. They call [release_build.py](scripts/release_build.py) to remap source, cache, home and temporary paths and check both binaries for leftover path prefixes. A direct Cargo build skips those safeguards. Use a clean checkout and inspect final archives for private metadata. See [release instructions](docs/releases.md#for-maintainers).

## Check a change

```sh
cargo build --workspace --locked
cargo test --workspace --locked
cargo run --locked -p wingapi-cli -- verify
```

Use a temporary copy of [Orbit Books](examples/orbit-books) to exercise changes. Keep tests deterministic and use synthetic data. Include relevant commands, expected behavior and any platform limitations in a pull request. For UI changes, include an English screenshot with local paths and account details excluded.

## Source map

| Crate | Responsibility |
| --- | --- |
| [wingapi-domain](crates/wingapi-domain) | Project types, request fields, redaction and documentation models |
| [wingapi-workspace](crates/wingapi-workspace) | Project storage, imports and validation |
| [wingapi-git](crates/wingapi-git) | Git operations, field diffs and conflict handling |
| [wingapi-http](crates/wingapi-http) | HTTP transport, streaming and timing |
| [wingapi-app](crates/wingapi-app) | Execution, scripting, assertions and documentation |
| [wingapi-desktop](crates/wingapi-desktop) | Native UI and background jobs |
| [wingapi-cli](crates/wingapi-cli) | Commands, MCP and exit status |

Contributions are made under [GPL-3.0-only](LICENSE). Preserve applicable third-party notices and update the [dependency inventory](THIRD_PARTY_NOTICES.md) when changing the lockfile.
