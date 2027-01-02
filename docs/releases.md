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

## Updating WingApi

The desktop app checks for stable releases at startup. Under **Settings → About**, you can turn off startup checks, check manually or resume a postponed update. The check requests only the public `SHA256SUMS` file from GitHub Releases. It sends no project data.

Choose **Download update** to fetch the matching package and verify its SHA-256 checksum. Save your changes and finish running tasks before selecting **Install and restart**. The update replaces the app and bundled CLI. Windows Setup and Debian packages may prompt for administrator permission. Portable installs and macOS app bundles need a writable installation directory. For manual installation, use the downloads above.

## For maintainers

The [desktop workflow](../.github/workflows/desktop.yml) builds and tests on pull requests, branch pushes and manual runs. Inspect its artifacts before the first release. Only pushing a matching version tag triggers publication after all four builds succeed.

### One-command stable release

On `main`, run the [release script](../scripts/release.py) with Python 3.11+, Git and Cargo. The local Cargo cache must contain the workspace dependency metadata. The script does not compile the app locally.

```sh
./scripts/release.py --dry-run
./scripts/release.py -m "新增 GitHub 自动更新，改进本地 Mock 调试"
```

The first command previews local changes without fetching or pushing. The second fetches tags and checks that your branch contains the remote main branch. Review the file list and enter `y` to publish. The script commits **all non-ignored changes**, including new files, deletions and unstaged edits, using the working copy of partially staged files. Set aside unrelated work before running it. Use `--yes` to skip confirmation.

By default the script increments the patch number of the latest stable tag. Pass a version such as `./scripts/release.py 0.2.0` to choose a higher version. An existing changelog section for that version takes priority. Otherwise use `-m` to describe the whole release, including pending changes. Without either, the script uses commit subjects since the last stable tag and a comparison link.

The script updates the Cargo and macOS versions, lockfile and changelog, then pushes the release commit on `main` and its tag atomically. A successful push starts the workflow. Check the tag run at the printed Actions link for the final result. If the push fails, the local commit and tag remain available for retry.

### Manual releases and prereleases

1. Match the workspace version in `Cargo.toml` and `CFBundleShortVersionString` in `Info.plist`. Update `Cargo.lock` and add a `## X.Y.Z` section to the [changelog](../CHANGELOG.md). The release workflow uses its contents as the release notes.
2. Test the intended source revision. Inspect package contents, signatures, license files and build paths. Confirm GitHub Actions can create releases.
3. Push a fresh tag for that revision when ready. For version `0.1.4`, `v0.1.4-rc.1` creates a prerelease and `v0.1.4` creates a stable release. Suffixes `-alpha.N`, `-beta.N` and `-rc.N` affect the release tag only. Asset names and app versions use the base version.
4. Verify the six assets, `SHA256SUMS` and the source for that tag. The workflow does not overwrite an existing release.
