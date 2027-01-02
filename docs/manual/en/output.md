# Output and exit codes

Use `--format json` (default), `ndjson` (line records) or `junit` (CI reports) with `ai run` and `ai batch`. Capture stdout, stderr and exit status.

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | Command succeeded. Check business results separately |
| 1 | CLI or local error |
| 2 | Invalid input, failed validation or nonempty `failures` in plain `send` |
| 3 | Permission denied |
| 4 | Execution or batch failed |
| 5 | Assertion failed in a single AI run |
| 6 | Project changed. Preview again |

## HTTP errors

On 0.1.4, a single HTTP 4xx or 5xx response may still exit with 0. Assert the exact expected status and inspect the checks. Development builds fail unexpected 4xx and 5xx responses.

## Functional and load reports

- `ai batch` returns `items` in plan order. Data-driven runs use zero-based `iteration`, `step` and `index`. Saved check positions in `failedAssertions` start at 1. Inspect both `failed` and `skipped`.
- Executing `load --format ndjson` streams progress. Read the final report from `data` on the `event=summary` line. Default JSON returns the report directly. Use `steps` to locate slow requests, `stages` to compare rates and `flows` for multi-step iterations.
- Check exit status and `state` first. Even with `thresholds.passed=true`, `reason=dropped` means some scheduled requests were never sent and the run exits 4. Check the concurrency cap, latency and load generator utilization.
