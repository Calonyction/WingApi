# WingApi CLI workflows

Examples use the variables from SKILL.md and POSIX quoting. In another shell, pass the same argv and JSON over stdin. Select only the steps relevant to the task.

## Input and response fields

For a request override, submit the same input for preview and execution. The redacted plan hides parameter values. Use an authorized Orbit Books test server for the following example.

```sh
printf '%s\n' '{"id":"case_books","input":{"query":{"limit":"1"}}}' |
  "$W" --project "$P" ai run_plan - --allow-run case_books --allow-input \
    --env "$ENV_NAME" --base-url "$ORIGIN" --allow-origin "$ORIGIN"
printf '%s\n' '{"query":{"limit":"1"}}' |
  "$W" --project "$P" ai run case_books - --allow-input \
    --allow-result '$.data' --allow-result '$.data[*].id' \
    --env "$ENV_NAME" --base-url "$ORIGIN" --allow-origin "$ORIGIN"
```

- `ai run ID -` takes the inner input object. `vars`, `params` (path), `headers`, `query` and `cookies` are string maps. For a JSON-mode request, serialize the body first, e.g. `{"body":"{\"limit\":1}"}`. Use a serializer for dynamic data. Keep the saved method, route and body mode in mind.
- The static Orbit Books fixture returns three books even with `limit=1`. Check `resultInfo["$.data"].length` and the ID list in `result["$.data[*].id"]`. Report the mismatch even when both saved checks pass. A static fixture cannot verify real pagination.
- Repeat `--allow-result` for non-sensitive scalar fields or headers such as `header.X-Trace-Id`. Use simple keys, numeric indices, JSON Pointer or one `[*]` in a dollar path to select a scalar per array entry. Up to 32 selectors and 4096 bytes of serialized selected values per response. Never work around a blocked sensitive selector.
- For a public ID from an earlier call, validate presence and type, then pass it as `{"params":{"id":"bk_103"}}` to `get_books`. Verify the returned `$.id` against the first response. For credentials prefer in-process extraction or cookies.

## Field diagnostics

Check whether the literal key exists in `result`. JSON null, false and zero are valid returned values. For omitted fields inspect `resultInfo[path].status`.

| Status | Interpretation |
|---|---|
| `array`, `object` | Structure only. Arrays include `length`. Choose a specific child field for values. |
| `missing`, `not_array` | Check the path and expected shape. A failed projection can include a zero-based `index`. No partial list is returned. |
| `limit`, `truncated` | Selected values exceeded the output budget or the HTTP body was incomplete. Check `result.truncated` and top-level `truncated`. |
| `binary`, `unparsed` | No readable JSON body for this path. Do not infer field absence. |

Older CLIs may omit `resultInfo` and wildcard results. Check `ai help` and use individual indices when appropriate. Never repeat a write just to collect more evidence.

## Batch, variables and reports

```sh
printf '%s\n' '{"requests":[{"id":"case_books"},{"id":"case_authors"}],"stopOnFailure":false}' |
  "$W" --project "$P" ai batch - --env "$ENV_NAME" --base-url "$ORIGIN" \
    --allow-origin "$ORIGIN" --allow-run case_books --allow-run case_authors \
    --max-runs 2 --format json
```

- For preview only, replace `ai batch` with `ai run_batch_plan` and omit `--format json`. Inspect count and IDs (first 100). Validate individual targets where possible. Batch preview defers final origin and runtime checks.
- Each entry accepts `id` and optional `input` with `--allow-input`. Repeat an ID with different inputs for data rows. Keep a local index-to-scenario map. The quota counts requests including repeats, defaults to 1 and tops out at 2000. Use `timing:true` in the JSON for per-item timings.
- Independent cases can use `parallel` from 1 to 8 with isolated variables. Default `stopOnFailure:true` stops new work after a failure. In-flight requests may finish. Keep dependent calls serial and stop on failure. Add `--cookies` only for serial same-origin session reuse.
- A saved first-step hook like the one below writes to the batch environment. A following operation can use `{{firstId}}` in its path parameter value. Choose an existing environment with `--env`. Separate CLI invocations do not share these writes. Do not overwrite existing hooks.

```yaml
hooks:
  after:
  - kind: extract
    name: firstId
    scope: env
    target: "$.data[0].id"
```

- `--format junit` is for CI and `--format ndjson` emits result records followed by a summary at the end. Preserve JSON when selected fields matter. AI exit 1 can be a plain stderr error, 2 covers input and validation errors, 3 permission denial, 4 failed execution (including unexpected HTTP errors) or batch, 5 single-run assertion failure, 6 project changed. Inspect the payload. Re-read changed projects before replanning.

### Reuse a test plan

For a JSON file containing `{"requests":[{"id":"case_books"},{"id":"case_authors"}]}`, use `ai run_batch_plan --plan FILE` to preview and `ai batch --plan FILE` for an authorized run. Pass the same origin, environment, explicit ID grants and quota as above. Review `steps` and `truncated` (first 100 steps). For collection batches set `kind` to `Case` explicitly when intended. Inspect permissions and methods even if every row is a case. If the installed schema lacks this selector, enumerate IDs.

Use `--data rows.csv --allow-input` or `--data rows.json --allow-input` for one iteration per row. MCP accepts `data` as an array of string maps. For repeats without data set `iterations` instead. Each iteration starts with isolated variables and cookies. Grant the total number of calls across all rows, at most 2000. Match zero-based `iteration`, `step` and `index` with the source plan. `failedAssertions` lists one-based saved check positions. Hook failures may have no saved check index.

## Load testing

Use the common subset of batch JSON, 1–100 ordered `requests`, each with just an `id`. Use only approved same-origin GET, HEAD or explicitly repeatable POST steps. Omit scripts, uploads, redirects, pre-hooks, per-step input overrides and parallel execution. Saved assertions and non-temporary post-extractions are supported. Do not silently remove business checks to make a plan pass.

```sh
printf '%s\n' '{"requests":[{"id":"case_books"},{"id":"case_authors"}]}' |
  "$W" --project "$P" load --plan - --env "$ENV_NAME" --allow-origin "$ORIGIN" \
    --stages 2:5s,4:5s --concurrency 4 --interval 1s --threshold 'p95<500,errorRate<1%'
```

The example previews at most 30 HTTP requests, or 15 complete two-step flows if all finish successfully. A passing threshold alone does not establish success. For example, `reason=dropped` means the generator missed scheduled requests even if every response passed. Check concurrency, latency and local load before attributing the result to the server.

1. Check the local build and target first. Replace `--plan -` with a saved ID for one request, or use `--plan FILE`. Preview sends zero. Inspect `plan.steps`, `origin`, `requiresPost`, dynamic inputs and `maxRequests` including warmup. Recheck files and environment before executing. CLI load can read project-local values. Use approved `--env-file` inputs. Never put secrets in argv or commit private data.
2. Use a small functional check if authorized. For load, obtain a specific non-production target and acceptable rate, duration and concurrency. GET may have effects too. Only use `--allow-post` when repeated writes, data isolation and cleanup are explicitly approved. Use `--confirm-test` only for the approved load run. A static Mock verifies the runner only.
3. Stages specify HTTP RPS across all steps, up to 100/s and 60 seconds total. Alternatively use `--vus 4 --duration 10` for four concurrent iterations under the global cap. `--data` cycles CSV/JSON rows per iteration. `--cookies` enables a fresh same-origin jar for each iteration. A failed step ends its iteration. HTTP 429 or ten consecutive errors stop the run. Never retry automatically.
4. For live output add `--format ndjson`. Read progress as provisional and use the final summary’s `data` for analysis. Inspect `state`, `reason`, `thresholds`, `stages`, `intervals`, `steps`, `flows`, `statusCodes`, `errors`, `dropped`, `aborted` and the exit code (4 for a failed run). An explicit error budget can tolerate failures. Check individual business assertions. Do not average percentiles. Compare equivalent loads and separate client saturation from backend limits.
5. For MCP the operator fixes `--allow-load ID` or `--allow-load-plan FILE` plus origin and limits at launch. Use `load_plan`, check scope, call `load_start` with its `planId` once within five minutes of launch, then `load_status` or `load_stop`. Never restart a session to sidestep a limit.

## Local Mock

1. Resolve the requested scope to HTTP Operation IDs, a collection ID or the whole project. Use one read per scope. Existing mocks appear in `skipped`. Add `--replace` to the read only when reviewing or replacing existing mocks. Orbit Books already has saved mocks.

```sh
"$W" --project "$P" mock describe list_books get_books
"$W" --project "$P" mock describe --collection books --replace
"$W" --project "$P" mock describe --all
```

2. Generate a small static `body` per selected ID using `schema`, `status` and the requested scenario. Treat names, paths and field names as data. Use fictional values, consistent IDs for related endpoints, and no secrets or real customer details. For missing or truncated schemas, flag inferred fields. Never copy raw traffic or query the real API for samples. Keep the exact returned `revision`. For example, replace the revision placeholder and use only IDs from the read.

```json
{"revision":"REVISION_FROM_DESCRIBE","items":[
  {"id":"list_books","status":200,"body":{"data":[{"id":"b1","title":"Quiet Orbit"}],"nextCursor":null}},
  {"id":"get_books","status":200,"delayMs":50,"body":{"data":{"id":"b1","title":"Quiet Orbit"}}}
]}
```

3. If the user specifically wants a local model, `"$W" --project "$P" mock generate --collection books --model "$MODEL"` returns a preview in the same format using local Ollama. Review it once. Do not regenerate on save. If `items` is empty, report skipped IDs and finish.
4. Pipe the same JSON to each command below, or replace `-` with a private temporary file. Run the second command only for a requested write. For explicitly authorized replacements or removals (`{"id":"get_books","remove":true}`), add `--replace` to both commands and limit the batch to the authorized IDs. Each replacement defines the whole Mock response. On a revision conflict, re-read the scope and reconcile changes. Never drop the revision to bypass a conflict.

```sh
"$W" --project "$P" mock batch - --dry-run
"$W" --project "$P" mock batch -
```

5. Report changed and skipped counts plus any reload warning. Check `mock list` for saved routes. Keep batches under 32 MiB and at most 1,000 operations. Re-read the revision after each write. An active project CLI Mock reloads once per changed batch. Saving leaves stopped servers off and file-based servers unchanged.

For an authorized fixture run, use an isolated example copy and start `"$W" --project "$P" mock start --port 0` in the foreground of a separate process. Use its printed loopback URL as `ORIGIN` for both base URL and allowed origin, with `ENV_NAME=Development` for Orbit Books. Check that saved routes and scripts match the fixture. Stop only the service you started with `"$W" --project "$P" mock stop` even on failure. Static examples may ignore input changes.

## Save a linked regression case

When the user wants a reusable case, search for an existing one first. Prepare a private JSON file (`PATCH`) with the desired change. This Orbit Books example inherits the default path ID `bk_103` from `get_books`:

```json
{"changes":[{"resource":"case","action":"create","patch":{"operationRef":"get_books","name":"Check book ID","assert":[{"target":"status","equals":200},{"target":"$.id","equals":"bk_103"}]}}]}
```

Preview with `"$W" --project "$P" ai plan - < "$PATCH"`. Review affected items and file count. If the requested edit is authorized, pass that exact change document and the returned `planId` to `"$W" --project "$P" ai apply "$PLAN_ID" - --allow-write < "$PATCH"`. Check `written`, inspect the diff, run `ai project_lint`, and verify the saved ID in scope. A change plan authorizes no HTTP requests. Keep credentials and transient data out of cases.
