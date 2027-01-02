# CLI setup

[Install WingApi](install.md) and choose **Settings → AI setup → Install CLI**. Open a new terminal and run `wingapi help`. Download or clone the [WingApi repository](https://github.com/Calonyction/WingApi) for the [Orbit Books example](../../../examples/orbit-books/README.md). Run the examples below from the **repository root** with `wingapi` on your PATH.

If the command is missing, use the bundled executable or build it with `cargo build --locked -p wingapi-cli`.

| Platform | Executable |
| --- | --- |
| macOS | `/Applications/WingApi.app/Contents/MacOS/wingapi-cli` |
| Windows | `.\wingapi.exe` in the installation directory |
| Linux | `wingapi` (Debian) or `./wingapi` in the extracted folder |
| Source build | `./target/debug/wingapi` or `.\target\debug\wingapi.exe` |

## Check the active CLI

On macOS and Linux run the commands below. On Windows use `Get-Command wingapi -All` to locate the executable.

```sh
command -v wingapi
wingapi ai help
wingapi load help
```

If multiple builds exist, compare the paths used by your terminal and AI client. Check for `run_batch_plan` and `--plan` in `ai help`, and `--stages` and `--threshold` in `load help`. Local builds can share a version number while supporting different options.

To update from source, run `cargo build --locked --release -p wingapi-cli` at the repository root. Use `./target/release/wingapi` directly or install it in a user directory on PATH. Check for a symlink to an app bundle before replacing an existing command. Update the [official Skill](skill.md) from the same source.

Try the [two-step preview](load.md) without starting a server.

## Send your first request

**Terminal 1** — Start the mock and leave it running. Only the Development environment in this example points to this local server.

```sh
wingapi --project examples/orbit-books mock start --port 8787
```

**Terminal 2** — Run the saved test for `GET /v1/books`.

```sh
wingapi --project examples/orbit-books send case_books --env Development
```

Look for `"status":200` and `"failures":[]`. The case checks the status and the presence of `$.data`. Keep the mock running for the AI examples. When finished, press **Ctrl+C** in terminal 1 or run `wingapi --project examples/orbit-books mock stop`.

See the [command reference](../../cli.md) and [exit codes](output.md).
