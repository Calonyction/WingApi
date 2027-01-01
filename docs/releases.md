# Installing WingApi

On the [WingApi Releases page](https://github.com/Calonyction/WingApi/releases), expand **Assets** under the version you want. If there is no release yet, [build from source](../CONTRIBUTING.md#build-from-source). Each package includes the desktop app and CLI.

| Platform | File to choose | Getting started |
| --- | --- | --- |
| macOS, Apple Silicon | `macOS-arm64.dmg` | Drag WingApi to Applications. |
| macOS, Intel | `macOS-x86_64.dmg` | Drag WingApi to Applications. |
| Windows x64 | `Windows-x86_64-Setup.exe` or `Windows-x86_64.zip` | Run the installer or extract the whole ZIP. |
| Linux x64 | `amd64.deb` or `Linux-x86_64.tar.gz` | Use the Debian package on compatible systems or unpack the archive and run `wingapi-desktop`. |

Compare the file's SHA-256 digest with the matching line in `SHA256SUMS` before installing. Use `shasum -a 256 FILE` on macOS, `sha256sum FILE` on Linux or `Get-FileHash FILE -Algorithm SHA256` in PowerShell. A checksum checks file integrity. The macOS app uses an ad hoc signature and is not notarized. Windows and Linux packages are unsigned. Your OS may warn or block installation.

Run `/Applications/WingApi.app/Contents/MacOS/wingapi-cli verify` on macOS. On Windows run `.\wingapi.exe verify` from the installation folder. On Linux use `wingapi verify` after installing the Debian package or `./wingapi verify` in the extracted directory.

## For maintainers

The [desktop workflow](../.github/workflows/desktop.yml) builds and tests on pull requests, branch pushes and manual runs. Inspect its artifacts before the first release. Only pushing a matching version tag triggers publication after all four builds succeed.

1. Match the workspace version in `Cargo.toml` and `CFBundleShortVersionString` in `Info.plist`. Update `Cargo.lock` and add a `## X.Y.Z` section to the [changelog](../CHANGELOG.md). The release workflow uses its contents as the release notes.
2. Test the intended source revision. Inspect package contents, signatures, license files and build paths. Confirm GitHub Actions can create releases.
3. Push a fresh tag for that revision when ready. For version `0.1.4`, `v0.1.4-rc.1` creates a prerelease and `v0.1.4` creates a stable release. Suffixes `-alpha.N`, `-beta.N` and `-rc.N` affect the release tag only. Asset names and app versions use the base version.
4. Verify the six assets, `SHA256SUMS` and the source for that tag. The workflow does not overwrite an existing release.
