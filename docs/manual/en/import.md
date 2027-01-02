# Import a project

Start with an empty project if you already have Postman, Apifox, OpenAPI or cURL data.

## Preview before importing
1. Open **New or import → Import** and choose a file or paste data. For one request, paste cURL.
2. Choose **Preview import**. Check request and case counts and unsupported fields. Include scripts only if needed.
3. Confirm the import. Check [variables](variables.md) and the test URL before trying a read-only request.

## Preview an import

Check the sample file from the repository root. Keep `--dry-run` to avoid writing files.

```sh
wingapi --project examples/orbit-books import fixtures/postman.json --include-steps --dry-run
```

Only a subset of Postman’s `pm` API is supported. Review [scripts](scripts.md) and credential references before enabling them.
