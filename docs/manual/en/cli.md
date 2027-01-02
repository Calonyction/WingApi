# CLI setup

[Install WingApi](install.md) and choose **Settings → AI setup → Install CLI**. Open a new terminal and run `wingapi help`. Download or clone the [WingApi repository](https://github.com/Calonyction/WingApi) for the [Orbit Books example](../../../examples/orbit-books/README.md). Run the examples below from the **repository root** with `wingapi` on your PATH.

If the command is missing, use the bundled executable or build it with `cargo build --locked -p wingapi-cli`.

| Platform | Executable |
| --- | --- |
| macOS | `/Applications/WingApi.app/Contents/MacOS/wingapi-cli` |
| Windows | `.\wingapi.exe` in the installation directory |
| Linux | `wingapi` (Debian) or `./wingapi` in the extracted folder |
| Source build | `./target/debug/wingapi` or `.\target\debug\wingapi.exe` |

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
