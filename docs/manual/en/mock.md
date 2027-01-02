# Local Mock

Use a local server to return a saved status and body while the backend is unavailable.

## Start and verify

1. Open **Extensions → Local Mock**. Check the operation’s method, path, response body and delay.
2. Pick a port and start the server. Set `baseUrl` in your test environment to the displayed local address.
3. Preview and send. For a 404, compare method and path with the route. Stop the server when done.

![Local Mock routes](../../assets/mock.png)

[Orbit Books](first.md) serves static data. Pagination does not change the count and writes do not persist.

## Batch generation (development builds)

Batch generation is unavailable in 0.1.4. If `wingapi mock help` shows `describe` and `batch`, ask the [Skill](skill.md) to read schemas and create fictional responses. Preview changes before saving. See the [batch example](https://github.com/Calonyction/WingApi/blob/main/skills/wingapi/references/workflows.md#local-mock).
