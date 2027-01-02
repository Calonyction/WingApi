# CLI command reference

[简体中文](cli.zh-CN.md) · [CLI setup](manual/en/cli.md) · [Exit codes](manual/en/output.md) · [WingApi Skill](manual/en/skill.md) · [Reuse a test plan](manual/en/load.md)

Use `wingapi [--project DIR] COMMAND`. Point `DIR` at the directory containing `wingapi.yaml`, or omit `--project` inside that directory. Replace uppercase arguments with your own values. Use `-` where supported to read standard input. Multiline examples use a POSIX shell.

Expand a command for syntax. Run examples in a project directory and replace filenames and IDs.

## Help

<details>
<summary><code>help</code> · <code>-h</code> · <code>--help</code> <span>Help</span></summary>

Show top-level commands.

`help` · `-h` · `--help`

```sh
wingapi help
```

</details>

<details>
<summary><code>ai help</code> · <code>mock help</code> · … <span>Group help</span></summary>

Show options and examples for the installed version.

`ai help` · `mcp help` · `protocol help` · `mock help` · `capture help` · `load help` · `docs help`

```sh
wingapi mock help
```

</details>

## Projects and requests

<details>
<summary><code>init</code> <span>Create a project</span></summary>

Create a local project.

`init [DIR]`

```sh
wingapi init demo
```

</details>

<details>
<summary><code>collections</code> · <code>new</code> <span>Collections</span></summary>

List collections or create one.

`collections` · `new NAME`

```sh
wingapi collections
```

</details>

<details>
<summary><code>list</code> · <code>search</code> <span>Find requests</span></summary>

Find operations and cases with their IDs, methods and paths.

`list [TEXT]` · `search [TEXT]`

```sh
wingapi list books
```

</details>

<details>
<summary><code>check</code> · <code>lint</code> <span>Validate</span></summary>

Resolve saved definitions and references without sending.

`check` · `lint`

```sh
wingapi check
```

</details>

<details>
<summary><code>git</code> <span>Changes</span></summary>

Show local project changes.

`git`

```sh
wingapi git
```

</details>

<details>
<summary><code>preview</code> · <code>curl</code> <span>Preview</span></summary>

Preview a request or generate cURL. Review values before sharing.

`preview ID` · `curl ID`

```sh
wingapi preview case_books --env Development
```

</details>

<details>
<summary><code>send</code> <span>Send</span></summary>

Send an operation or case. Add `--events` for SSE or `--output FILE` for a download.

`send ID [--env NAME] [--var KEY=VALUE] [--allow-scripts] [--allow-upload] [--capture]`

```sh
wingapi send case_books --env Development
```

</details>

<details>
<summary><code>case</code> <span>Save a case</span></summary>

Save a linked case. Omit `--bind` for a snapshot.

`case ID NAME [--bind] [--status 200]`

```sh
wingapi case list_books "Check status" --bind --status 200
```

</details>

<details>
<summary><code>diff</code> <span>Compare responses</span></summary>

Compare two response files. Add `--ignore-volatile` to ignore volatile fields.

`diff BEFORE AFTER`

```sh
wingapi diff before.json after.json --ignore-volatile
```

</details>

<details>
<summary><code>protocol</code> <span>Protocol file</span></summary>

Run a protocol definition. See `protocol help` for WebSocket and gRPC examples.

`protocol FILE`

```sh
wingapi protocol request.json
```

</details>

<details>
<summary><code>verify</code> · <code>probe /lab/echo</code> <span>Local checks</span></summary>

Run the built-in import check or a local network probe. Run these directly without `--project`.

`verify` · `probe /lab/echo`

```sh
wingapi verify
```

</details>

## AI automation and MCP

<details>
<summary><code>ai tools</code> · <code>ai TOOL</code> <span>Tools</span></summary>

List read-only tools and schemas or invoke a named tool. Use - for JSON on stdin.

`ai tools` · `ai TOOL [JSON]`

```sh
wingapi ai tools
```

</details>

<details>
<summary><code>ai search</code> · <code>ai get</code> · <code>ai preview</code> <span>Find and preview</span></summary>

Search, inspect a definition or preview a request.

`ai search [TEXT]` · `ai get ID` · `ai preview ID`

```sh
wingapi ai preview case_books --env Development
```

</details>

<details>
<summary><code>ai run</code> <span>Single run</span></summary>

Run an operation or case. Use --allow-input for overrides. See [input overrides](manual/en/regression.md).

`ai run ID [JSON] --allow-origin ORIGIN`

```sh
wingapi ai run case_books --env Development --allow-origin http://127.0.0.1:8787
```

</details>

<details>
<summary><code>ai batch</code> <span>Batch test</span></summary>

Save this ordered list as `flow.json` to use it for both functional and load testing.

```json
{"requests":[{"id":"case_books"},{"id":"case_authors"}]}
```

```sh
wingapi ai run_batch_plan --plan flow.json --env Development \
  --allow-run case_books --allow-run case_authors --allow-origin http://127.0.0.1:8787 --max-runs 2
wingapi ai batch --plan flow.json --env Development \
  --allow-run case_books --allow-run case_authors --allow-origin http://127.0.0.1:8787 --max-runs 2
```

The first command previews. The second sends requests. Review `steps`, `count` and `truncated` first. Preview lists up to 100 steps. The runner rechecks the origin before each send. Use `--plan -` for stdin.

- For cases only, use `{"collectionId":"books","kind":"Case"}` with `--allow-collection books`. The default collection selector picks operations and may include writes.
- For functional tests, choose either `"iterations":3` or `--data rows.csv --allow-input` (also accepts a JSON array of objects). Iterations are isolated. Serial steps can share variables and optional `--cookies`. Parallelism ranges from 1 to 8 with isolated parallel steps.
- Set `--max-runs` to steps times iterations, up to 2000 requests. Execution accepts `--format json|ndjson|junit`. See [CI](manual/en/ci.md).

</details>

<details>
<summary><code>ai plan</code> · <code>ai apply</code> · <code>ai undo</code> <span>Project changes</span></summary>

Preview, apply or undo a project change.

`ai plan -` · `ai apply PLAN_ID - --allow-write` · `ai undo UNDO_ID --allow-write`

```sh
wingapi ai plan - < changes.json
```

</details>

<details>
<summary><code>ai import_plan</code> · <code>ai import_apply</code> <span>Import</span></summary>

Plan or apply an import.

`ai import_plan -` · `ai import_apply - --allow-write`

```sh
wingapi ai import_plan - < import.json
```

</details>

<details>
<summary><code>ai capture_list</code> · <code>ai capture_plan</code> · <code>ai capture_apply</code> <span>Captured traffic</span></summary>

Read summaries with --allow-capture --capture-file HAR. Add --allow-values for conversion and --allow-write to save.

`ai capture_list` · `ai capture_plan -` · `ai capture_apply PLAN_ID -`

```sh
wingapi ai capture_list --allow-capture --capture-file sample.har
```

</details>

<details>
<summary><code>mcp config</code> · <code>mcp</code> <span>Connect a client</span></summary>

Generate client settings or serve MCP over stdio. Read-only by default.

`mcp config [--allow-mock]` · `mcp [--stdio]`

```sh
wingapi mcp config
```

</details>

## Imports and script dependencies

<details>
<summary><code>import</code> <span>Import</span></summary>

Accept a file, Postman directory or stdin. Check compatibility with --dry-run first.

`import FILE [--dry-run]`

```sh
wingapi import sample.json --dry-run
```

</details>

<details>
<summary><code>postman-run</code> <span>Run a collection</span></summary>

Run a Postman collection with optional CSV or JSON data.

`postman-run COLLECTION --allow-origin ORIGIN [--data FILE]`

```sh
wingapi postman-run collection.json --allow-origin http://127.0.0.1:8787 --data tests.csv
```

</details>

<details>
<summary><code>packages list</code> · <code>packages install</code> · <code>packages remove</code> <span>Script packages</span></summary>

List, install or remove versioned script packages.

`packages list` · `packages install NAME@VERSION [--file PATH]` · `packages remove NAME@VERSION`

```sh
wingapi packages list
```

</details>

## Mock, capture and load commands

<details>
<summary><code>mock list</code> · <code>mock save</code> · <code>mock remove</code> <span>Responses</span></summary>

List, save or remove mocks.

`mock list` · `mock save ID [--status CODE] [--body FILE] [--delay-ms N]` · `mock remove ID`

```sh
wingapi mock list
```

</details>

<details>
<summary><code>mock start</code> · <code>mock status</code> · <code>mock stop</code> <span>Server controls</span></summary>

Start, inspect or stop the local server.

`mock start [--port PORT]` · `mock status` · `mock stop`

```sh
wingapi mock start --port 8787
```

</details>

<details>
<summary><code>mock describe</code> · <code>mock generate</code> · <code>mock batch</code> · <code>mock reload</code> <span>Batch · development</span></summary>

Development builds · Inspect, generate, batch and reload.

`mock describe ID` · `mock generate ID --model NAME` · `mock batch FILE [--dry-run]` · `mock reload`

```sh
wingapi mock describe --collection books --replace
```

</details>

<details>
<summary><code>capture start</code> · <code>capture browser-files</code> <span>Start capture</span></summary>

Start capture or export the browser extension.

`capture start ORIGIN` · `capture browser-files DIR`

```sh
wingapi capture start http://127.0.0.1:8787
```

</details>

<details>
<summary><code>capture list</code> · <code>capture get</code> · <code>capture diff</code> <span>Read entries</span></summary>

List, inspect or compare HAR entries.

`capture list HAR` · `capture get HAR ID` · `capture diff HAR BEFORE AFTER`

```sh
wingapi capture list sample.har --filter books
```

</details>

<details>
<summary><code>capture import</code> <span>Convert entries</span></summary>

Convert to api, case or mock. Preview by default.

`capture import HAR [--as TYPE] [--apply]`

```sh
wingapi capture import sample.har --as case
```

</details>

<details>
<summary><code>load</code> <span>Load test</span></summary>

Preview a load test. Use --confirm-test only on authorized non-production targets.

```sh
wingapi load case_books --env Development --allow-origin http://127.0.0.1:8787
wingapi load --plan flow.json --env Development --allow-origin http://127.0.0.1:8787 \
  --stages 2:5s,5:5s --concurrency 4 --interval 1s --threshold 'p95<500,errorRate<1%'
```

- Use one saved ID or the `flow.json` above. Load plans accept 1–100 serial same-origin steps containing only `id`. Use GET, HEAD or explicitly authorized repeatable POST (`--allow-post`). Declarative assertions and non-temporary post-extractions are supported. Scripts, pre-hooks, uploads and redirects are disabled. A failed step ends its iteration.
- Choose `--rps N --duration S`, fixed concurrency with `--vus N --duration S`, or `--stages RPS:seconds,...`. Limits across **all** steps are 100 HTTP requests/s, 32 concurrent requests and 60 seconds plus optional `--warmup 0..10`. Set timeouts with `--timeout-ms`. Cycle CSV/JSON rows with `--data FILE`. Optional `--cookies` lasts one iteration.
- Verify the target, request budget and side effects before adding `--confirm-test`. Use `--format ndjson` for live progress and a final summary. Review `state`, `reason`, `dropped`, `stages`, `intervals`, `steps` and `flows`. Latency is in milliseconds. Failures are rejected by default unless covered by an explicit `errorRate` budget. Missed thresholds, no samples or dropped requests fail with exit 4.
- Start a separate MCP session with `mcp --allow-load-plan flow.json --env Development --allow-origin http://127.0.0.1:8787 --stages 2:5s,5:5s` or use `--allow-load ID`. Call `load_plan`, then `load_start` with its `planId`, then `load_status` or `load_stop` in the same session. One start is permitted within five minutes of launch.

</details>

## Documentation and sites

<details>
<summary><code>docs sites</code> · <code>docs list</code> · <code>docs translations</code> <span>Sites and languages</span></summary>

Inspect sites, pages and translation progress.

`docs sites` · `docs list` · `docs translations`

```sh
wingapi docs sites
```

</details>

<details>
<summary><code>docs tree</code> · <code>docs set-tree</code> <span>Outline</span></summary>

Read or update the outline.

`docs tree` · `docs set-tree FILE --if-match VERSION`

```sh
wingapi docs tree --site catalog
```

</details>

<details>
<summary><code>docs get</code> · <code>docs generate</code> <span>Read and generate</span></summary>

Read or generate a page.

`docs get ID` · `docs generate ID`

```sh
wingapi docs get list_books
```

</details>

<details>
<summary><code>docs check</code> · <code>docs preview</code> <span>Check and preview</span></summary>

Check or preview a draft.

`docs check ID [FILE]` · `docs preview ID [FILE]`

```sh
wingapi docs preview list_books draft.md
```

</details>

<details>
<summary><code>docs set</code> <span>Save a page</span></summary>

Save against a version. Both set and set-tree accept --dry-run.

`docs set ID FILE --if-match VERSION`

```sh
wingapi docs set list_books draft.md --if-match VERSION --dry-run
```

</details>

<details>
<summary><code>docs validate</code> · <code>docs build</code> <span>Validate and export</span></summary>

Validate docs or export a single HTML file or a static site.

`docs validate` · `docs build --output FILE` · `docs build --format site --output DIR`

```sh
wingapi docs build --site catalog --output catalog.html
```

</details>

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
| Search and inspect | `api_search` · `api_get` · `model_search` · `model_get` |
| Preview and run | `run_plan` · `run_batch_plan` |
| Review and edit | `change_plan` · `change_preview` · `change_apply` · `change_undo` |
| Scripts and history | `script_scan` · `script_check` · `git_status` · `git_diff` · `git_history` · `activity_list` |
| Import and captures | `import_plan` · `import_apply` · `capture_list` · `capture_get` · `capture_diff` · `capture_har` · `capture_status` · `capture_clear` · `capture_plan` · `capture_apply` |
| Run session | `run_start` · `run_get` · `run_list` · `run_diff` · `run_cancel` |

Tools depend on permissions. Pass the same grants to `ai tools` to inspect the list. Each CLI invocation creates a new session. Use one MCP connection to track a run across calls.

## Related guides

- <a id="mcp"></a>[MCP](manual/en/mcp.md)
- <a id="preview-an-import"></a>[Migration](manual/en/import.md)
- <a id="documentation"></a>[Write and export API docs](manual/en/publish.md)
- <a id="generate-and-batch-local-mocks"></a>[Local mock and batch generation](manual/en/mock.md)
