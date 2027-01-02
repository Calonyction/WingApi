# Cases and assertions

A case saves test inputs and expectations. Each assertion checks one condition on the response.

## Save a case

Open a saved request, choose **Save as case** and name the test.

- **Linked cases** follow the operation. Use them to vary query parameters.
- **Snapshots** keep an independent request for changes to the body or auth.

## Check the result

Open **Check books** in [Orbit Books](first.md), inspect **Assertions** and send the case.

| Check | Expected |
| --- | --- |
| HTTP status | `200` |
| JSON path | `$.data` exists |

![Case and assertion checks](../../assets/checks.png)

Both checks can pass even when pagination is wrong. For a one-item limit, check the length of `data` too. See [automated tests](regression.md).
