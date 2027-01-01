# Reviewing an API project in Git

Open the directory containing `wingapi.yaml`. WingApi can work with an existing Git repository or a project directory without Git. Install Git to use the desktop Git panel.

| Path | Contents |
| --- | --- |
| `wingapi.yaml` | Collections, environment definitions and shared variables |
| `services/` | Requests, parameters, actions and saved mock responses |
| `cases/` | Test inputs, assertions and references to operations |
| `models/` | Optional shared response models |
| `docs/sites/` | Site outlines and titles |
| `docs/guides/` and `docs/api/` | Source Markdown for guides and endpoints |
| `docs/en/` | English versions of the source pages |
| `.wingapi-local/` | Machine-local values. Exclude this directory from Git and archives. |

## Try a review

1. Copy [Orbit Books](../examples/orbit-books) outside the source tree and open the copy in WingApi. Initialize a separate Git repository there if you want to practice branching.
2. Save a baseline, then add a query parameter to **Books → List books** on a new branch.
3. Open **Git changes**. Compare the field view with the side-by-side YAML diff. Check the request ID and any linked cases.
4. Update the example and assertions. Run the local mock and the relevant case before merging.
5. Review the staged files for credentials, local paths and personal data.

Preserve stable IDs when moving endpoints. A linked case uses its parent’s request definition. A snapshot can keep its own copy. When resolving conflicts, inspect both the request and its references and run `wingapi check` again.

![Resolving an example conflict](assets/conflict.png)
