# AI regression tests

Start the mock in [CLI setup](cli.md). Run the following from the repository root. No model is required.

## Select cases from a diff

Give an assistant with the [Skill](skill.md) a specific task.

> Map the Git diff to HTTP paths and WingApi cases. List normal, boundary and invalid inputs. Flag uncovered branches. Preview only, without sending.

## Run one case

```sh
wingapi --project examples/orbit-books ai preview case_books --env Development
```

Check path, environment and assertion count. A read-only preview can show `canSend:false`. Once authorized, run the case.

```sh
wingapi --project examples/orbit-books ai run case_books \
  --env Development --allow-origin http://127.0.0.1:8787 \
  --allow-result '$.data[0].id'
```

## Decide what passed

Check for HTTP 200 in `httpStatus`, two passing assertions and the first ID in `result["$.data[0].id"]`. Report the case, expectations, actual values and missing evidence. After a disconnect, verify whether the server processed a write before retrying.

## Override inputs

```sh
printf '%s\n' '{"query":{"limit":"1"}}' |
  wingapi --project examples/orbit-books ai run case_books - \
    --env Development --allow-origin http://127.0.0.1:8787 \
    --allow-input --allow-result '$.data[1].id'
```

If the limit is one and a second ID is returned, the pagination check fails. This mock always returns three books, so it cannot verify real pagination. Development builds also support `$.data[*].id` and explain omitted fields in `resultInfo`.

[Batch regression and CI reports](ci.md)
