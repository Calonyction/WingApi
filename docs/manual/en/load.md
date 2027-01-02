# Load testing

Test only authorized non-production targets. Practice with the [local mock](first.md).

## Preview a plan

In the workspace choose **Collection ⋯ → Automated tests**, select and order the steps, check them under **Functional**, then switch to **Load testing**. For one request choose **Request ⋯ → Load testing**. Select fixed RPS, fixed concurrency or step load. Try 2 requests per second for 10 seconds. Preview and verify the origin and request budget.

## Reuse a two-step CLI plan

Run both previews in one POSIX shell at the repository root. The mock can stay offline.

```sh
PLAN='{"requests":[{"id":"case_books"},{"id":"case_authors"}]}'
ORIGIN=http://127.0.0.1:8787
printf '%s' "$PLAN" | wingapi --project examples/orbit-books ai run_batch_plan --plan - \
  --env Development --allow-origin "$ORIGIN" --allow-run case_books --allow-run case_authors --max-runs 2
printf '%s' "$PLAN" | wingapi --project examples/orbit-books load --plan - \
  --env Development --allow-origin "$ORIGIN" --stages 2:5s,4:5s --interval 1s \
  --threshold 'p95<500,errorRate<1%'
```

Expect `count=2` from the first preview and `sent=0` with `plan.maxRequests=30` from the second. The two steps share a budget of 2 × 5 + 4 × 5 requests. One complete flow requires two requests.

To execute, start the [sample mock](cli.md) and verify the origin. Replace `ai run_batch_plan` with `ai batch` in the first command. After separate load authorization, append `--confirm-test --format ndjson` to the second. A local mock verifies the workflow and reporting only.

## Read the report

Start the test after confirmation. Review failures, errors and actual throughput before P95, the time within which about 95% of requests finish. Stop if errors rise.

Iterations isolate variables and optional cookies. All steps share the HTTP rate limit. Declarative assertions and post-extractions are supported. Scripts, uploads and redirects are disabled. See [CLI and MCP options](../../cli.md).
