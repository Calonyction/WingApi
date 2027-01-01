# CLI and local MCP

Build with `cargo build --locked -p wingapi-cli`. The examples below start at the WingApi repository root. WingApi stores project data in the selected directory. Keep local settings separate with `WINGAPI_STATE_DIR` when needed.

## Read a project

```sh
./target/debug/wingapi --project examples/orbit-books check
./target/debug/wingapi --project examples/orbit-books list
./target/debug/wingapi --project examples/orbit-books ai preview case_books --base-url http://127.0.0.1:8787
```

The preview describes the request without sending it. Inspect the method, path, query names and assertion count. A read-only session can report `"ready":true` and `"canSend":false` together.

## Preview an import

```sh
./target/debug/wingapi --project examples/orbit-books import fixtures/postman.json --include-steps --dry-run
```

The compatibility report describes the detected endpoints and issues. Review inherited steps and environment URLs. File uploads need to be selected again. WingApi implements a subset of the Postman scripting API.

## Send a request

Start the [example mock](../examples/orbit-books/README.md) first. These commands use the same project as the desktop app.

```sh
./target/debug/wingapi --project examples/orbit-books mock list
./target/debug/wingapi --project examples/orbit-books send case_books --env Development
```

Check the process exit status in automation. Review `failures` for assertion details. For CLI requests, enable scripts only after reviewing them and their destinations.

## Documentation

```sh
./target/debug/wingapi --project examples/orbit-books docs sites
./target/debug/wingapi --project examples/orbit-books docs translations
./target/debug/wingapi --project examples/orbit-books docs validate
./target/debug/wingapi --project examples/orbit-books docs build --site catalog --format site --output orbit-site
```

Use a new output path. The main outline includes every collection. The catalog outline selects three. Review both languages and every included example before publishing. Open `index.html` from the output directory and select English to inspect the result.

## MCP

Choose **AI setup** in the desktop app for a read-only connection. Alternatively, print a local client configuration.

```sh
./target/debug/wingapi --project examples/orbit-books mcp config
```

The configuration includes absolute paths. Keep it on your device. The client launches the server over standard input and output. The desktop app can stay closed. Edit and test permissions are separate. Review what your chosen AI client may transmit before connecting a project.

See [Security and privacy](../SECURITY.md).
