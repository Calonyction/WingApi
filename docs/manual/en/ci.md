# Batch tests and CI/CD

Install the CLI in CI, check out the project and start the [sample mock](cli.md) in the background. Wait for the port and stop that server during cleanup.

## Run a batch

```sh
printf '%s\n' '{"requests":[{"id":"case_books"},{"id":"case_authors"}],"stopOnFailure":false}' |
  wingapi --project examples/orbit-books ai batch - \
    --env Development --allow-origin http://127.0.0.1:8787 \
    --allow-run case_books --allow-run case_authors --max-runs 2 \
    --format junit > wingapi.xml
```

Use explicit case IDs. Collections select operations by default and may include writes. For linked cases only, set `"kind":"Case"` and check the preview before sending.

## Keep the evidence

Preserve the exit code and upload `wingapi.xml` as a JUnit report even on failure. Expect two passing cases. Choose [JSON output](output.md) up front for individual details to avoid replaying requests.
