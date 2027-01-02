# Troubleshooting

## Desktop

**Missing Local Mock?** Enable it under Extensions in 0.1.4. Avoid running a CLI mock on the same port.

**Wrong host after switching environments?** Check for hardcoded URLs and inspect [variable sources](variables.md).

**Lost login?** Restarting clears cookies. Check the project, environment and [cookie settings](settings.md).

## CLI and AI

| Symptom | What to check |
| --- | --- |
| Connection refused | Check `mock status`, port 8787 and the Development environment. |
| `MISSING_VARIABLES` · `NOT_READY` | Inspect `ai preview`, `missingVariables` and `reason`. Check environment, inputs, scripts and uploads. |
| `PERMISSION_DENIED` · `ORIGIN_DENIED` | Check the allowed ID, origin, remaining quota and expiry with `capabilities_get` in the same session. |
| `PROJECT_CHANGED` | Refresh and review a new plan before applying changes. |
| `TRANSPORT_FAILED` | If `remoteOutcome` is `unknown`, check the business record before retrying a write. |
