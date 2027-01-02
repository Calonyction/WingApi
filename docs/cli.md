# CLI and MCP guide

[简体中文](cli.zh-CN.md)

Run your first API test against a local mock, automate a regression suite, or connect an AI client to the same WingApi project.

## Quick start

[Install WingApi](releases.md) and choose **Settings → AI setup → Install CLI**. Open a new terminal and run `wingapi help`. Download or clone the [WingApi repository](https://github.com/Calonyction/WingApi) for the [Orbit Books example](../examples/orbit-books/README.md). Run the examples below from the **repository root** with `wingapi` on your PATH.

**Terminal 1** — Start the mock and leave it running. Only the Development environment in this example points to this local server.

```sh
wingapi --project examples/orbit-books mock start --port 8787
```

**Terminal 2** — Run the saved test for `GET /v1/books`.

```sh
wingapi --project examples/orbit-books send case_books --env Development
```

Look for `"status":200` and `"failures":[]`. The case checks the status and the presence of `$.data`. Keep the mock running for the AI examples. When finished, press **Ctrl+C** in terminal 1 or run `wingapi --project examples/orbit-books mock stop`.

Prefer the desktop app? Open `examples/orbit-books`, select **Books → List books**, choose **Development** and click **Send** while the CLI mock runs. The first title should be *The Quiet Orbit*.

## CLI commands

Use `wingapi [--project DIR] COMMAND`. Point `DIR` at the directory containing `wingapi.yaml`, or omit `--project` inside that directory. Replace uppercase arguments with your own values. Use `-` where supported to read standard input. Multiline examples use a POSIX shell.

If the command is missing, use the bundled executable or build it with `cargo build --locked -p wingapi-cli`.

| Platform | Executable |
| --- | --- |
| macOS | `/Applications/WingApi.app/Contents/MacOS/wingapi-cli` |
| Windows | `.\wingapi.exe` in the installation directory |
| Linux | `wingapi` (Debian) or `./wingapi` in the extracted folder |
| Source build | `./target/debug/wingapi` or `.\target\debug\wingapi.exe` |

### Help

| Command after `wingapi` | Purpose |
| --- | --- |
| `help` · `-h` · `--help` | Show top-level commands. |
| `ai help` · `mcp help` · `protocol help` · `mock help` · `capture help` · `load help` · `docs help` | Show options and examples for the installed version. |

### Projects and requests

| Command after `wingapi` | Purpose |
| --- | --- |
| `init [DIR]` | Create a local project. |
| `collections` · `new NAME` | List collections or create one. |
| `list [TEXT]` · `search [TEXT]` | Find operations and cases with their IDs, methods and paths. |
| `check` · `lint` | Resolve saved definitions and references without sending. |
| `git` | Show local project changes. |
| `preview ID` · `curl ID` | Preview a request or generate cURL. Review values before sharing. |
| `send ID` | Send an operation or case. Add `--events` for SSE or `--output FILE` for a download. |
| `case ID NAME [--bind] [--status 200]` | Save a linked case. Omit `--bind` for a snapshot. |
| `diff BEFORE AFTER` | Compare two response files. Add `--ignore-volatile` to ignore volatile fields. |
| `protocol FILE` | Run a protocol definition. See `protocol help` for WebSocket and gRPC examples. |
| `verify` · `probe /lab/echo` | Run the built-in import check or a local network probe. Run these directly without `--project`. |

### AI automation and MCP

| Command after `wingapi` | Purpose |
| --- | --- |
| `ai tools` · `ai TOOL [JSON]` | List read-only tools and schemas or invoke a named tool. Use - for JSON on stdin. |
| `ai search [TEXT]` · `ai get ID` · `ai preview ID` | Search, inspect a definition or preview a request. |
| `ai run ID [JSON] --allow-origin ORIGIN` | Run an operation or case. Use --allow-input for overrides. |
| `ai batch - --allow-origin ORIGIN --max-runs N` | Read a batch from stdin. Add --allow-collection ID for collection runs. |
| `ai plan -` · `ai apply PLAN_ID - --allow-write` · `ai undo UNDO_ID --allow-write` | Preview, apply or undo a project change. |
| `ai import_plan -` · `ai import_apply - --allow-write` | Plan or apply an import. |
| `ai capture_list` · `ai capture_plan -` · `ai capture_apply PLAN_ID -` | Read summaries with --allow-capture --capture-file HAR. Add --allow-values for conversion and --allow-write to save. |
| `mcp config [--allow-mock]` · `mcp [--stdio]` | Generate client settings or serve MCP over stdio. Read-only by default. |

See [AI tools](#ai-tools) for TOOL names.

### Imports and script dependencies

| Command after `wingapi` | Purpose |
| --- | --- |
| `import FILE [--dry-run]` | Accept a file, Postman directory or stdin. Check compatibility with --dry-run first. |
| `postman-run COLLECTION --allow-origin ORIGIN [--data FILE]` | Run a Postman collection with optional CSV or JSON data. |
| `packages list` · `packages install NAME@VERSION [--file PATH]` · `packages remove NAME@VERSION` | List, install or remove versioned script packages. |

### Mock, capture and load commands

| Command after `wingapi` | Purpose |
| --- | --- |
| `mock list` · `mock save ID` · `mock remove ID` | List, save or remove mocks. |
| `mock start [--port PORT]` · `mock status` · `mock reload` · `mock stop` | Start, inspect, reload or stop the local server. |
| `mock describe ID` · `mock generate ID --model NAME` · `mock batch FILE [--dry-run]` | Read schemas, generate previews or configure mocks in bulk. The first two also accept --collection ID or --all. |
| `capture start ORIGIN` · `capture browser-files DIR` | Start capture or export the browser extension. |
| `capture list HAR` · `capture get HAR ID` · `capture diff HAR BEFORE AFTER` | List, inspect or compare HAR entries. |
| `capture import HAR [--as TYPE] [--apply]` | Convert to api, case or mock. Preview by default. |
| `load ID --allow-origin ORIGIN [--confirm-test]` | Preview a load test. Use --confirm-test only on authorized non-production targets. |

### Documentation and sites

| Command after `wingapi` | Purpose |
| --- | --- |
| `docs sites` · `docs list` · `docs translations` | Inspect sites, pages and translation progress. |
| `docs tree` · `docs set-tree FILE --if-match VERSION` | Read or update the outline. |
| `docs get ID` · `docs generate ID` | Read or generate a page. |
| `docs check ID [FILE]` · `docs preview ID [FILE]` | Check or preview a draft. |
| `docs set ID FILE --if-match VERSION` | Save against a version. Both set and set-tree accept --dry-run. |
| `docs validate` · `docs build --output FILE` · `docs build --format site --output DIR` | Validate docs or export a single HTML file or a static site. |

### Read a project

```sh
wingapi --project examples/orbit-books check
wingapi --project examples/orbit-books list books
wingapi --project examples/orbit-books preview case_books --env Development
```

`--env NAME` selects an environment. Repeat `--var KEY=VALUE` to override variables for `preview`, `curl` or `send`. Review scripts and destinations before using `--allow-scripts`. File uploads require `--allow-upload`. For client certificates use `--client-cert FILE` and `--client-key FILE`.

## AI regression tests

The `ai` commands return structured data for agents and CI. They work with the desktop app closed and require no model or MCP server. Start with a read-only search and preview.

```sh
wingapi --project examples/orbit-books ai search books
wingapi --project examples/orbit-books ai get case_books
wingapi --project examples/orbit-books ai preview case_books --env Development
```

`ready:true` means the preview can be prepared. `canSend:false` is normal for read-only access. Check the method, path, target environment and assertion count before sending.

### Run one case

```sh
wingapi --project examples/orbit-books ai run case_books \
  --env Development --allow-origin http://127.0.0.1:8787 \
  --allow-result '$.data' --allow-result '$.data[*].id'
```

On builds with list selection, `resultInfo["$.data"].length` is 3 and `result["$.data[*].id"]` contains the three book IDs. Check `wingapi ai help` for support. Older builds can select individual values such as `$.data[0].id`.

Repeat `--allow-result` for non-sensitive scalars, a header such as `header.X-Trace-Id`, or one `[*]` projection. Up to 32 selectors share 4096 bytes of selected values per response. Check `resultInfo` for missing paths, incomplete bodies and size limits. An omitted field is not necessarily absent from the response.

### Override input

```sh
printf '%s\n' '{"query":{"limit":"1"}}' |
  wingapi --project examples/orbit-books ai run case_books - \
    --env Development --allow-origin http://127.0.0.1:8787 \
    --allow-input --allow-result '$.data'
```

`vars`, `params`, `headers`, `query` and `cookies` take string maps. Serialize a JSON `body` as a string. This mock serves static data, so changing `limit` still returns three books. The saved checks verify status and field presence, not pagination.

### Run a batch

```sh
printf '%s\n' '{"requests":[{"id":"case_books"},{"id":"case_authors"}],"stopOnFailure":false}' |
  wingapi --project examples/orbit-books ai batch - \
    --env Development --allow-origin http://127.0.0.1:8787 \
    --allow-run case_books --allow-run case_authors --max-runs 2
```

Expect `finished=2`, `failed=0`, `skipped=0` and four passing assertions. Use `ai run_batch_plan` in place of `ai batch` to preview the list. Final destination and runtime checks may be deferred.

> Choose explicit case IDs for regression. A batch using `collectionId` selects operations, including writes and deletes, and excludes linked cases.

- Each entry accepts `id` and optional `input` with `--allow-input`. Repeat IDs with different inputs to cover boundary values.
- The quota defaults to one request. Set `--max-runs` from 1 to 2000 and `--ttl` from 1 to 3600 seconds.
- Serial runs share local variables and optionally same-origin cookies with `--cookies`. For independent cases set `parallel` to 1–8. Parallel requests use isolated variables. The default `stopOnFailure:true` stops scheduling new requests after failure.
- Choose `--format json`, `--format ndjson` or `--format junit` for `ai run` and `ai batch`. To save a CI report, append `--format junit > wingapi.xml` to the execution command. Avoid replaying writes just to change formats.

## WingApi Skill

Install the official skill to let an agent use the CLI directly. In **Settings → AI setup → Official skill**, choose **Install in Codex** or **Install in Claude Code**. Select **Copy prompt** and paste it into a new chat. The example includes your local CLI and project paths. The installer leaves existing folders unchanged.

If your build lacks these buttons, copy the entire [skill directory](../skills/wingapi) including `references/` to `$HOME/.agents/skills/wingapi/` for [Codex](https://developers.openai.com/codex/skills/) or `$HOME/.claude/skills/wingapi/` for [Claude Code](https://code.claude.com/docs/en/skills). Try this prompt in the source repository.

```text
Use the WingApi skill to inspect examples/orbit-books. Find the Books cases, list their expected results and preview case_books in Development. Do not send requests or edit files.
```

The skill uses the CLI with your local account's permissions. MCP access settings apply to the MCP connection separately.

## MCP

MCP lets an AI client search, preview and run tools in one WingApi project. Choose **one** of the connection methods below. Start read-only.

### Desktop setup

1. Open your project and go to **Settings → AI setup → MCP · Current project**. Keep **Read only** selected.
2. With the Codex CLI installed, select **Install MCP in Codex**, then **Test connection**. For another client, open **Manual setup** and copy the MCP configuration.
3. Reconnect the client. Ask it to call `capabilities_get`, verify `projectId` and use `api_search` and `run_plan` to preview a saved case. The default connection has `write:false` and `execution:null`.

### Manual setup over stdio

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

### Allow one test request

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

### Permissions

| Option | Access granted |
| --- | --- |
| `--allow-run ID` · `--allow-origin ORIGIN` | Restrict execution to listed IDs and one scheme, host and optional port. Omit paths from the origin. |
| `--allow-input` · `--allow-result PATH` | Permit request overrides or selected response values. |
| `--allow-values` · `--allow-scripts` | Read sanitized definitions and script source, or permit scripts to run. Review inherited scripts first. |
| `--allow-write` · `--allow-delete` | Apply reviewed edits. Deletion requires both flags. Sending needs separate access. |
| `--allow-mock` · `--allow-capture` | Enable local mock controls or capture tools as needed. |

Keep tokens and grant keys out of shared configs and shell history. For local AI runs, `--env-file FILE` reads a JSON object with string values. Check what your AI client sends to its provider. See [Security and privacy](../SECURITY.md).

## AI tools

Use `wingapi ai help` for syntax and `wingapi ai tools` for read-only input schemas. Use `wingapi --project DIR ai TOOL JSON` to call a tool. For MCP, use the client's tool list to see the current session's permissions.

```sh
wingapi --project examples/orbit-books ai capabilities_get
wingapi --project examples/orbit-books ai project_lint
wingapi --project examples/orbit-books ai api_search '{"kind":"Case","fields":["id","method","path"],"limit":20}'
```

| Workflow | Commands after `ai` |
| --- | --- |
| Project and resources | `capabilities_get` · `project_lint` · `project_refresh` · `collection_list` · `resource_get` |
| Search and inspect | `search` · `get` · `api_search` · `api_get` · `model_search` · `model_get` |
| Preview and run | `preview` · `run_plan` · `run_batch_plan` · `run` · `batch` |
| Review and edit | `change_plan` · `change_preview` · `change_apply` · `change_undo` · `plan` · `apply` · `undo` |
| Scripts and history | `script_scan` · `script_check` · `git_status` · `git_diff` · `git_history` · `activity_list` |
| Import and captures | `import_plan` · `import_apply` · `capture_list` · `capture_get` · `capture_diff` · `capture_har` · `capture_status` · `capture_clear` · `capture_plan` · `capture_apply` |
| Run session | `run_start` · `run_get` · `run_list` · `run_diff` · `run_cancel` |

Tools depend on permissions. Pass the same grants to `ai tools` to inspect the list. Each CLI invocation creates a new session. Use one MCP connection to track a run across calls.

For a saved change, preview with `ai plan -` and review the affected files. Pass the returned `planId` and the same JSON to `ai apply PLAN_ID - --allow-write`. If the project changed, preview again. `ai undo UNDO_ID --allow-write` restores the last eligible change. See [worked examples](../skills/wingapi/references/workflows.md).

## Preview an import

```sh
wingapi --project examples/orbit-books import fixtures/postman.json --include-steps --dry-run
```

`import FILE` accepts supported Postman, Apifox, OpenAPI and cURL inputs. Review the compatibility report before removing `--dry-run`. Check environment URLs, script permissions and where variables will be stored. Choose `--storage local`, `shared`, `keychain` or `template` for supported imports.

- `postman-run COLLECTION --allow-origin ORIGIN --data FILE` iterates CSV or JSON test data. Review every operation before running a collection.
- `packages list`, `packages install NAME@VERSION` and `packages remove NAME@VERSION` manage script dependencies. WingApi supports a subset of the Postman scripting API.

## Mock, capture and load

| Command | Usage |
| --- | --- |
| `mock list` · `mock save ID` · `mock remove ID` | Inspect, save or remove a mock. Set `--status`, `--delay-ms` or `--body FILE` when saving. |
| `mock start` · `mock status` · `mock stop` | Serve saved mocks on loopback. `--port 0` picks a free port. |
| `mock describe` · `mock generate` · `mock batch` · `mock reload` | On supported builds, inspect operation schemas, generate examples with a local Ollama model, import mock data or reload saved routes. Check `mock help`. Use `mock batch FILE --dry-run` to preview. |
| `capture start ORIGIN` · `capture browser-files DIR` | Capture authorized traffic or export the browser extension. See `capture help` for proxy options. |
| `capture list HAR` · `capture get HAR ID` · `capture diff HAR BEFORE AFTER` | Browse and compare requests in a local HAR file. |
| `capture import HAR --as case` | Preview a conversion to `api`, `case` or `mock`. Add `--apply` to save. |

The following load test only previews the plan. Look for `sent:0`. Use `--confirm-test` only on an authorized non-production environment. POST requires `--allow-post` too. `load help` lists limits for concurrency, RPS, warmup and duration.

```sh
wingapi --project examples/orbit-books load case_books \
  --env Development --allow-origin http://127.0.0.1:8787
```

### Generate and batch local mocks

1. Run `wingapi --project examples/orbit-books mock describe --collection books --replace` to inspect the HTTP operations and schemas. Here `--replace` includes existing mocks in the preview. This command does not write files.
2. Ask your AI assistant to create fictional responses from the schemas. Save the returned `revision` and an `items` array of objects with `id`, `status` and `body` in `mocks.json`. See the [batch JSON example](../skills/wingapi/references/workflows.md#local-mock). For a local Ollama model, use `mock generate --collection books --model NAME --replace` to produce a preview.
3. Validate with `wingapi --project examples/orbit-books mock batch mocks.json --replace --dry-run`. Only remove `--dry-run` if you intend to overwrite those mocks. Omit `--replace` throughout to keep existing mocks.

## Documentation

```sh
wingapi --project examples/orbit-books docs sites
wingapi --project examples/orbit-books docs translations
wingapi --project examples/orbit-books docs validate
wingapi --project examples/orbit-books docs build --site catalog --format site --output orbit-site
```

Open `orbit-site/index.html`. Use a new output directory each time, or omit `--format site` and provide a new HTML filename for a single file. Use `--lang en` or `--lang zh-CN` when editing bilingual pages.

- `docs list`, `docs get ID` and `docs generate ID` list, read or generate pages.
- `docs check ID FILE` and `docs preview ID FILE` inspect a draft. Use the version from `docs get ID` for `docs set ID FILE --if-match VERSION --dry-run`.
- `docs tree` reads the outline. Preview updates with `docs set-tree FILE --if-match VERSION --dry-run`. Remove `--dry-run` only when ready to write.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| Connection refused | Check `mock status`, port 8787 and the Development environment. |
| `MISSING_VARIABLES` · `NOT_READY` | Inspect `ai preview`, `missingVariables` and `reason`. Check environment, inputs, scripts and uploads. |
| `PERMISSION_DENIED` · `ORIGIN_DENIED` | Check the allowed ID, origin, remaining quota and expiry with `capabilities_get` in the same session. |
| `PROJECT_CHANGED` | Refresh and review a new plan before applying changes. |
| `TRANSPORT_FAILED` | If `remoteOutcome` is `unknown`, check the business record before retrying a write. |

**Exit codes.** For AI runs, 0 means the command succeeded, 1 a CLI error, 2 invalid input or a failed check of the project, 3 permission denied, 4 execution or batch failure, 5 a single-run assertion failure and 6 a changed project. Plain `send` exits with 2 on nonempty `failures`. Read stderr as well as stdout.

Current source builds fail unexpected HTTP 4xx and 5xx responses in `send`, `ai run` and `ai batch`. An exact matching status assertion allows expected errors if all other checks pass. Older builds may return 0 for a single HTTP error. Always check the HTTP status, assertions and intended business result.
