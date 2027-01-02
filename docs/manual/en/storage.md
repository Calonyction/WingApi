# Storage and privacy

Projects live in local folders. Review these files before committing or archiving.

| Path | Contents |
| --- | --- |
| `wingapi.yaml` | Collections, environments and shared variables |
| `services/` | Requests, scripts and mock responses |
| `cases/` · `models/` | Cases, assertions and models |
| `docs/` | Site outlines and translated content |
| `.wingapi-local/` | Plaintext local values. Exclude from Git and archives |

## Protect credentials

Store secrets in the [system credential store](auth.md). Review bodies, headers and samples before sharing cURL, exporting docs or sending results to AI. See [security notes](https://github.com/Calonyction/WingApi/blob/main/SECURITY.md).
