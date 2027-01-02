# Connect over MCP

MCP lets an AI client search, preview and run tools in one WingApi project. Choose **one** of the connection methods below. Start read-only.

## Desktop setup

1. Open your project and go to **Settings → AI setup**. Keep **Read only** selected.
2. With the Codex CLI installed, select **Install MCP in Codex**, then **Test connection**. For another client, open **Manual setup** and copy the MCP configuration.
3. Reconnect the client. Ask it to call `capabilities_get`, verify `projectId` and use `api_search` and `run_plan` to preview a saved case. The default connection has `write:false` and `execution:null`.

![Desktop permissions](../../assets/ai.png)

## Manual setup over stdio

```sh
wingapi --project examples/orbit-books mcp config
```

This prints a configuration with absolute paths. For clients that accept `mcpServers` JSON, merge the generated `wingapi` entry into your existing configuration. Preserve other servers. If the client has separate command and arguments fields, copy the corresponding values. The generated output looks like this on macOS.

```json
{
  "mcpServers": {
    "wingapi": {
      "command": "/Applications/WingApi.app/Contents/MacOS/wingapi-cli",
      "args": ["--project", "/Users/demo/WingApi/examples/orbit-books", "mcp"]
    }
  }
}
```

Use the paths printed on your machine. The client starts `wingapi --project DIR mcp` and exchanges messages over standard input and output. There is no HTTP port. Running `mcp` directly waits for protocol messages. You can close the desktop app.

## Allow one test request

In the desktop app, select the saved request and test environment, verify the origin, apply access and update the client configuration. Revoke access or return to read-only when done. Desktop test grants allow one send within five minutes.

For a manually managed server, start the local mock first. Replace the generated `args` array with the following arguments, using the absolute path to your own example directory.

```json
[
  "--project", "/Users/demo/WingApi/examples/orbit-books", "mcp",
  "--env", "Development",
  "--allow-run", "case_books",
  "--allow-origin", "http://127.0.0.1:8787",
  "--max-runs", "1", "--ttl", "300"
]
```

Reconnect and ask the agent to call `run_plan` with `{"id":"case_books"}`, pass its `planId` to `run_start`, then use the returned `runId` with `run_get` in the same session. Expect HTTP 200 and two passing checks. Manual quotas apply per server process. Restore read-only arguments and reconnect afterwards.

## Permissions

| Option | Access granted |
| --- | --- |
| `--allow-run ID` · `--allow-origin ORIGIN` | Restrict execution to listed IDs and one scheme, host and optional port. Omit paths from the origin. |
| `--allow-input` · `--allow-result PATH` | Permit request overrides or selected response values. |
| `--allow-values` · `--allow-scripts` | Read sanitized definitions and script source, or permit scripts to run. Review inherited scripts first. |
| `--allow-write` · `--allow-delete` | Apply reviewed edits. Deletion requires both flags. Sending needs separate access. |
| `--allow-mock` · `--allow-capture` | Enable local mock controls or capture tools as needed. |

Keep tokens and grant keys out of shared configs and shell history. For local AI runs, `--env-file FILE` reads a JSON object with string values. Check what your AI client sends to its provider. See [Security and privacy](../../../SECURITY.md).
