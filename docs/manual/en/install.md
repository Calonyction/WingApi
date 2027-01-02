# Install and update

[Download WingApi](https://github.com/Calonyction/WingApi/releases/latest). Every package includes the desktop app and [CLI](cli.md). No account is required.

## Choose a package

| System | File | Installation |
| --- | --- | --- |
| macOS | `arm64.dmg` for Apple Silicon or `x86_64.dmg` for Intel | Drag into Applications |
| Windows x64 | `Setup.exe` or `.zip` | Run setup or extract the whole archive |
| Linux x64 | `.deb` or `.tar.gz` | Install the Debian package or extract and run `wingapi-desktop` |

## Update

Save your work and quit. Download the new package for your platform and check its digest against the release’s `SHA256SUMS` before installing. Extract portable builds to a fresh directory, then reopen your project.

In 0.1.4 the macOS package is not notarized and Windows and Linux packages are unsigned. If your OS warns you, verify the source and review the [installation notes](https://github.com/Calonyction/WingApi/blob/main/docs/releases.md).
