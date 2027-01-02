# Load testing

Test only authorized non-production targets. Practice with the [local mock](first.md).

## Preview a plan

In the workspace choose **Collection ⋯ → Automated tests**, select and order the steps, check them under **Functional**, then switch to **Load testing**. For one request choose **Request ⋯ → Load testing**. Select fixed RPS, fixed concurrency or step load. Try 2 requests per second for 10 seconds. Preview and verify the origin and request budget.

## Read the report

Start the test after confirmation. Review failures, errors and actual throughput before P95, the time within which about 95% of requests finish. Stop if errors rise.

Iterations isolate variables and optional cookies. All steps share the HTTP rate limit. Declarative assertions and post-extractions are supported. Scripts, uploads and redirects are disabled. See [CLI and MCP options](../../cli.md).
