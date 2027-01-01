<p align="center">
  <img src="crates/wapi-desktop/assets/Wapi.svg" alt="Wapi" width="96">
</p>

<h1 align="center">Wapi</h1>

<p align="center">
  <strong>A lighter, faster API client.</strong><br>
  Local storage. Git collaboration.
</p>

<p align="center">
  macOS · Windows · Linux · <a href="LICENSE">GPL-3.0-only</a> &nbsp; | &nbsp; <a href="README.zh-CN.md">简体中文</a>
</p>

<p align="center">
  <strong><a href="https://github.com/Calonyction/Wapi/releases/latest">Download Wapi</a></strong> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="docs/releases.md">Installation</a> ·
  <a href="#benchmarks">Benchmarks</a> ·
  <a href="#feature-comparison">Feature comparison</a> ·
  <a href="#project-workflow">Screenshots</a> ·
  <a href="docs/cli.md">CLI &amp; MCP</a> ·
  <a href="SECURITY.md">Security</a>
</p>

## Overview

Wapi is an open-source API client built with **Rust** and **CPUI**. Debug requests on the desktop, run tests from the CLI and generate docs from the same local API definitions. No Wapi account required.

| Area | What Wapi offers |
| :--- | :--- |
| [High performance](#benchmarks) | The desktop app used [**27.5 MiB**](#desktop-performance) in our tests. The CLI ran 1,000 sequential local GETs in [**366 ms**](#cli-performance). |
| [Git integration](#local-projects-and-git) | Review field-level changes, spot potential breaking changes and resolve three-way merge conflicts. |
| [Deep AI integration](#ai-and-mcp-integration) | Let AI agents search APIs and preview edits over MCP. Grant editing and request permissions separately. |
| [Data control](#data-control-and-request-configuration) | Keep projects local, choose your Git remote and store secrets in the OS credential store. |
| [API documentation](#api-documentation) | Edit Chinese and English side by side, manage multiple sites and export offline HTML. |

## Quick start

[Install Wapi](docs/releases.md) or [run it from source](#run-from-source). Clone this repository or extract the source ZIP to get the [Orbit Books](examples/orbit-books) example in `examples/orbit-books`.

Use either the desktop app or the CLI to send `GET /v1/books` to a local mock server. No API key is needed.

### Desktop app

1. Open `examples/orbit-books` as a project. Select the **Development** environment, then **Books → List books**.
2. In **Extensions**, enable and open **Local Mock**. Set the port to `8787` and select **Start Mock**.
3. Return to the workspace and select **Send**. Expect HTTP `200` and `The Quiet Orbit` as the first title in the response.

### Command line

The desktop package includes the CLI. Run both commands from the repository root. If `wapi` isn’t on your `PATH`, substitute the [installed executable path](docs/releases.md) or the [local build path](#run-from-source).

**Terminal 1** — Start the local mock server.

```sh
wapi --project examples/orbit-books mock start --port 8787
```

**Terminal 2** — Run the linked test. It checks for HTTP `200` and a `$.data` field in the response.

```sh
wapi --project examples/orbit-books send case_books --env Development
```

If all assertions pass, the output includes `"failures":[]`. Press **Ctrl+C** in terminal 1 to stop the server.

[Preview a Postman import](docs/cli.md#preview-an-import) · [Connect an AI client](docs/cli.md#mcp) · [Export offline docs](#validate-the-project-and-export-offline-documentation)

## Benchmarks

Both benchmarks ran on the same Apple silicon Mac using Wapi **0.1.4**.

[![Minimized desktop memory and total CLI time for 1,000 sequential GET requests on localhost](docs/assets/benchmarks.svg)](docs/benchmark.md)

### Desktop performance

Wapi uses Rust and CPUI for its native desktop app. Postman and Apifox use Electron.

| Desktop app | Median process tree footprint | Processes | Installed size |
| --- | ---: | ---: | ---: |
| **Wapi 0.1.4** | **27.5 MiB** | **1** | **37.2 MiB** |
| Postman 12.42.3 | 617.8 MiB | 4 | 478.8 MiB |
| Apifox 2.8.53 | 875.5 MiB | 11 | 734.6 MiB |

With windows minimized, Wapi’s median memory footprint was **95.5% lower than Postman’s** and **96.9% lower than Apifox’s** across seven samples per app. Each app kept its existing workspace, so background activity may have varied.

### CLI performance

| CLI workload | Wapi 0.1.4 | Postman CLI 1.41.0 | Apifox CLI 2.2.4 |
| --- | ---: | ---: | ---: |
| One local GET | **13.50 ms** | 2,286.59 ms | 3,136.87 ms |
| 20 GETs with 50 ms of server delay each | **1.087 s** | 3.468 s | 3.123 s |
| 1,000 GETs to distinct paths | **0.366 s** | 11.420 s | 12.956 s |
| Peak RSS during the 1,000-request run | **15.1 MiB** | 510.7 MiB | 570.0 MiB |

For 1,000 sequential GET requests to distinct local paths, Wapi’s median runtime was **96.8% shorter than Postman CLI’s** and **97.2% shorter than Apifox CLI’s**.

All three clients used the same local HTTP server. Each result is the median of three runs after one warm-up, with the client order rotated each round. Timing covers startup through exit, including project loading and request execution. Authentication and reporting may affect results.

[Methodology and scripts](docs/benchmark.md) · [Desktop samples](docs/measurements/desktop.csv) · [CLI samples](docs/measurements/cli.json)

## Feature comparison

[Git](#local-projects-and-git) · [AI & MCP](#ai-and-mcp-integration) · [Requests](#data-control-and-request-configuration) · [Protocols](#protocol-clients-and-traffic-analysis) · [API docs](#api-documentation) · [Testing](#migration-and-automated-testing) · [Mock & load](#mocking-and-load-testing)

✅ Supported · 🟡 Conditional (beta, limited scope or external tools) · ⚪ Not built in · — Unverified

Wapi entries reflect the **0.1.4** source and tests. Postman and Apifox entries follow their [official documentation](#comparison-sources). Availability varies by version and plan.

### Local projects and Git

| Feature | Wapi | Postman | Apifox |
| :--- | :---: | :---: | :---: |
| Local HTTP requests | ✅ | ✅ | ✅ |
| Version control for project files | ✅ | ✅ | 🟡 |
| Review API changes | ✅ | ✅ | ✅ |
| Stage selected files and commit to Git | ✅ | 🟡 | 🟡 |
| Git rebase and stash | ✅ | 🟡 | 🟡 |
| Three-way Git merges | ✅ | 🟡 | 🟡 |
| Field-level API diffs in Git | ✅ | — | — |
| Flag removed fields and newly required parameters | ✅ | — | — |

- **Wapi** uses system Git directly in the desktop app to track YAML requests, tests and Markdown docs.
- **Postman** Native Git uses Collection v3 YAML. Commit and merge in a terminal or Git client.
- **Apifox** supports external Git in Offline Space (beta). Cloud projects offer sprint branches and OpenAPI repository connections.

### AI and MCP integration

| Feature | Wapi | Postman | Apifox |
| :--- | :---: | :---: | :---: |
| Local MCP server | ✅ | ✅ | 🟡 |
| Search API definitions over MCP | ✅ | ✅ | 🟡 |
| Edit requests or collections over MCP | ✅ | ✅ | 🟡 |
| Inspect field-level Git diffs over MCP | ✅ | — | — |
| Preview a batch and apply it by plan ID | ✅ | — | — |
| Undo the last batch of edits | ✅ | — | — |
| Separate grants for edits and network requests | ✅ | — | — |
| Limit requests by origin, count and expiry | ✅ | — | — |

- **Wapi** starts with read-only MCP access. A desktop test grant allows one run of the selected request against the approved origin within five minutes.
- **Postman** requires an API key for local MCP access and lets you select a toolset.
- **Apifox** uses a personal access token for private projects. Its newer MCP server supports editing APIs and tests in beta.

Check your AI client’s data settings before connecting. It may send tool output to its model provider. See [Security and privacy](SECURITY.md).

### Data control and request configuration

| Feature | Wapi | Postman | Apifox |
| :--- | :---: | :---: | :---: |
| HTTP / REST | ✅ | ✅ | ✅ |
| Query, path and header parameters | ✅ | ✅ | ✅ |
| JSON, forms and file uploads | ✅ | ✅ | ✅ |
| Environment variables | ✅ | ✅ | ✅ |
| Inspect variable values and scopes | ✅ | ✅ | ✅ |
| Local-only variable values | ✅ | ✅ | ✅ |
| Cookie management | ✅ | ✅ | ✅ |
| OAuth 2.0 and token refresh | ✅ | ✅ | ✅ |
| Custom CAs and client certificates | ✅ | ✅ | ✅ |
| Custom proxy settings | ✅ | ✅ | ✅ |

**Wapi** shows each variable’s source and overrides. It stores ordinary local values in plain text under `.wapi-local/` by default. Store secrets in the OS credential store and reference them with `{{vault:token}}`.

The desktop app reuses same-origin cookies by default. Manage them per project and environment in **Settings → Cookies**. Only the setting persists across restarts.

**Postman** offers Postman Vault. **Apifox** excludes local variable values from team sync.

### Protocol clients and traffic analysis

| Feature | Wapi | Postman | Apifox |
| :--- | :---: | :---: | :---: |
| Server-sent events (SSE) | ✅ | ✅ | ✅ |
| GraphQL queries and variables | ✅ | ✅ | ✅ |
| Bidirectional WebSocket messages | ✅ | ✅ | ✅ |
| gRPC server reflection | ✅ | ✅ | ✅ |
| gRPC streaming | ✅ | ✅ | ✅ |
| Inspect outgoing requests | ✅ | ✅ | ✅ |
| HAR import | ✅ | ✅ | ✅ |
| Capture requests with a browser extension | ✅ | ✅ | — |
| Compare responses by JSON Pointer and ignore volatile fields | ✅ | — | — |

**Wapi** supports GraphQL introspection and local schemas, plus all four gRPC call types. Turn requests captured by the [browser extension](extensions/browser) or proxy into tests or mocks.

### API documentation

| Feature | Wapi | Postman | Apifox |
| :--- | :---: | :---: | :---: |
| Generate API reference pages | ✅ | ✅ | ✅ |
| Markdown editing | ✅ | ✅ | ✅ |
| Request and response examples | ✅ | ✅ | ✅ |
| Multiple documentation sites per project | ✅ | — | ✅ |
| Side-by-side Chinese and English editing | ✅ | — | — |
| Missing and outdated translation alerts | ✅ | — | — |
| Local translation and editing with Ollama | ✅ | — | — |
| Export a static site directory | ✅ | — | — |
| HTML documentation export | ✅ | — | ✅ |
| Self-contained offline HTML | ✅ | — | — |
| Hosted documentation | 🟡 | ✅ | ✅ |
| Site access control | 🟡 | ✅ | ✅ |
| Send requests from published pages | ⚪ | ✅ | ✅ |

- **Wapi** [exports a standalone HTML file](#validate-the-project-and-export-offline-documentation) by default. Add `--format site` to build a static directory for your own hosting and access controls.
- **Postman** publishes interactive documentation through Fern.
- **Apifox** supports multiple hosted sites and HTML export. Its documentation doesn’t specify whether offline exports are self-contained.

Wapi’s documentation editor supports tabs and autosave. If another program changes a file, the editor preserves your draft and the external changes.

### Migration and automated testing

| Feature | Wapi | Postman | Apifox |
| :--- | :---: | :---: | :---: |
| cURL import | ✅ | ✅ | ✅ |
| OpenAPI / Swagger import | ✅ | ✅ | ✅ |
| Postman Collection 2.x import | ✅ | ✅ | ✅ |
| Check script compatibility before import | ✅ | — | — |
| Pre-request and post-response scripts | ✅ | ✅ | ✅ |
| JavaScript assertions | ✅ | ✅ | ✅ |
| Pass response values to subsequent requests | ✅ | ✅ | ✅ |
| Link test cases to API definitions | ✅ | — | ✅ |
| Data-driven tests with CSV or JSON | 🟡 | ✅ | ✅ |
| Batch runs from the CLI | ✅ | ✅ | ✅ |
| JSON and JUnit reports | ✅ | ✅ | ✅ |
| Scheduled test runs | 🟡 | ✅ | ✅ |

**Migration** — Wapi also imports Apifox projects and Postman v3 HTTP directories. Scripts support a subset of the `pm` API and versioned single-file CommonJS packages. [Preview an import](docs/cli.md#preview-an-import).

**Execution** — Run imported Postman collections against CSV or JSON data. Sequential requests can share variables. Wapi runs up to eight requests in parallel. Schedule runs through CI or a system scheduler.

### Mocking and load testing

| Feature | Wapi | Postman | Apifox |
| :--- | :---: | :---: | :---: |
| Local mock server | ✅ | ✅ | ✅ |
| Mock from saved response examples | ✅ | ✅ | ✅ |
| Concurrent load tests | ✅ | ✅ | ✅ |
| Fixed request rate in RPS | ✅ | — | — |
| Load test reports | ✅ | ✅ | ✅ |

**Wapi** can start a local mock server from the desktop app, CLI or MCP. Configure path parameters, status codes and delays. Load tests support warm-up, timeouts and fixed concurrency. Reports include throughput, errors and P50, P90, P95 and P99 latency.

## Project workflow

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/dark.png">
    <img src="docs/assets/light.png" width="100%" alt="Wapi desktop showing the API collection, request parameters and JSON response">
  </picture>
</p>

[Orbit Books](examples/orbit-books) includes 64 endpoints, eight linked tests and two documentation sites. In a Git checkout, try making the optional `limit` parameter on `GET /v1/books` required.

1. **Review the change.** Add `required: true` to the `limit` field in the [API definition](examples/orbit-books/services/books/list_books.yaml). The [Git panel](docs/git.md) flags this as a potential breaking change.
2. **Run the test.** The [linked test](examples/orbit-books/cases/books.yaml) already sends `limit=3`. Run `case_books` using the [CLI quick start](#command-line). Both assertions should pass.
3. **Update the docs.** The [reference page](examples/orbit-books/docs/api/list_books.md) uses `<Params />` to read the parameter definitions. [Rebuild the docs](#validate-the-project-and-export-offline-documentation) to see `limit` marked as required.

| [Git review](docs/git.md) | [AI permissions](docs/cli.md#mcp) |
| --- | --- |
| [![Git diff](docs/assets/git.png)](docs/assets/git.png) | [![AI permissions](docs/assets/ai.png)](docs/assets/ai.png) |
| [Documentation editor](docs/cli.md#documentation) | [Generated API reference](docs/assets/reference.png) |
| [![Documentation editor](docs/assets/docs.png)](docs/assets/docs.png) | [![API reference](docs/assets/reference.png)](docs/assets/reference.png) |

[Environments](docs/assets/environments.png) · [Assertions](docs/assets/checks.png) · [Local mock](docs/assets/mock.png) · [Merge conflicts](docs/assets/conflict.png) · [Browser extension](extensions/browser)

## Run from source

Install [rustup](https://rustup.rs/) and the [platform prerequisites](CONTRIBUTING.md#build-from-source). Rustup selects the toolchain specified in [rust-toolchain.toml](rust-toolchain.toml). Run these commands from the repository root.

**Launch the desktop app**

```sh
cargo run --locked -p wapi-desktop
```

**Build the CLI**

```sh
cargo build --locked -p wapi-cli
```

In the [CLI quick start](#command-line), replace `wapi` with `./target/debug/wapi` or `.\target\debug\wapi.exe` in PowerShell.

### Validate the project and export offline documentation

After building the CLI, check the example project, review translations and export the `catalog` site. These commands work without a running mock server.

```sh
./target/debug/wapi --project examples/orbit-books check
./target/debug/wapi --project examples/orbit-books docs translations --site catalog
./target/debug/wapi --project examples/orbit-books docs validate --site catalog
./target/debug/wapi --project examples/orbit-books docs build --site catalog --output orbit.html
```

Open `orbit.html` in a browser. Choose a new file name for each export. [Export a static site](docs/cli.md#documentation) · [CLI and MCP guide](docs/cli.md)

## Comparison sources

Reviewed January 1, 2027 (UTC). Desktop framework details come from [Wapi’s dependencies](crates/wapi-desktop/Cargo.toml) and the macOS builds of Postman 12.42.3 and Apifox 2.8.53. Apifox CLI 2.2.4 report formats were checked with `apifox run --help`.

| Area | Wapi source | Postman docs | Apifox docs |
| :--- | :--- | :--- | :--- |
| Local and Git | [Git](crates/wapi-git/src) | [Offline](https://learning.postman.com/docs/getting-started/basics/using-api-client/) · [Native Git](https://learning.postman.com/docs/use/native-git/overview) · [YAML](https://learning.postman.com/docs/use/native-git/develop-locally) · [Diff](https://learning.postman.com/docs/postman-cli/postman-cli-workspace/postman-workspace-sync) · [Workspaces](https://learning.postman.com/docs/collaborating-in-postman/using-workspaces/overview) | [Offline](https://docs.apifox.com/offline-space) · [Git](https://docs.apifox.com/7230090m0) · [Branches](https://docs.apifox.com/merge-sprint-branch) · [Roles](https://docs.apifox.com/member-roles-and-permissions) |
| AI and MCP | [MCP](crates/wapi-app/src/automation) · [Grants](crates/wapi-app/src/automation/desktop.rs) | [MCP](https://learning.postman.com/docs/reference/postman-api/postman-mcp-server/overview) · [Tools](https://github.com/postmanlabs/postman-mcp-server) · [CLI](https://learning.postman.com/docs/postman-cli/postman-cli-run-collection) | [MCP](https://docs.apifox.com/apifox-mcp-server) · [Beta tools](https://docs.apifox.com/8395000m0) · [Setup](https://docs.apifox.com/6327888m0) · [Tokens](https://docs.apifox.com/5723694m0) · [CLI](https://docs.apifox.com/cli-command-options) |
| Data and auth | [HTTP](crates/wapi-http/src) | [Vault](https://learning.postman.com/docs/use/postman-vault/use-vault-secrets) · [Variables](https://learning.postman.com/latest-v-12/docs/use/send-requests/variables/variables) · [OAuth](https://learning.postman.com/docs/use/send-requests/authorization/oauth-20/) · [Cookies](https://learning.postman.com/docs/use/send-requests/response-data/cookies) · [TLS](https://learning.postman.com/docs/use/send-requests/authorization/certificates) · [Proxy](https://learning.postman.com/docs/getting-started/installation/proxy/) | [Local values](https://docs.apifox.com/doc-5537409) · [Variables](https://docs.apifox.com/5537409m0) · [Scopes](https://docs.apifox.com/doc-5537408) · [OAuth](https://docs.apifox.com/oauth2) · [Cookies](https://docs.apifox.com/create-and-send-cookie) · [TLS](https://docs.apifox.com/ca-and-client-certificates/) · [Proxy](https://docs.apifox.com/network-proxy) |
| Protocols | [gRPC](crates/wapi-app/src/protocols) · [HAR](crates/wapi-cli/src/capture.rs) | [Clients](https://learning.postman.com/docs/use/send-requests/protocols/protocols) · [Parameters](https://learning.postman.com/docs/use/send-requests/create-requests/parameters) · [GraphQL](https://learning.postman.com/docs/use/send-requests/protocols/graphql/graphql-overview) · [gRPC](https://learning.postman.com/docs/use/send-requests/protocols/grpc/using-service-definition) · [Streaming](https://learning.postman.com/docs/use/send-requests/protocols/grpc/grpc-request-interface/) · [SSE](https://blog.postman.com/support-for-server-sent-events/) · [Socket.IO](https://learning.postman.com/latest-v-12/docs/use/send-requests/protocols/websocket/create-a-socketio-request) · [Console](https://learning.postman.com/docs/use/send-requests/response-data/troubleshooting-api-requests/) · [Interceptor](https://learning.postman.com/docs/use/capturing-request-data/interceptor) · [Capture](https://learning.postman.com/docs/use/capturing-request-data/capturing-http-requests) · [Comparison](https://learning.postman.com/docs/tests-and-scripts/performance-testing/performance-test-metrics) | [HTTP](https://docs.apifox.com/5220199m0) · [Body](https://docs.apifox.com/5220200m0) · [GraphQL](https://docs.apifox.com/graphql) · [gRPC](https://docs.apifox.com/grpc) · [SSE](https://docs.apifox.com/sse) · [WebSocket](https://docs.apifox.com/websocket) · [Socket.IO](https://docs.apifox.com/socketio) · [Requests](https://docs.apifox.com/actual-request) · [HAR](https://docs.apifox.com/import-har) · [Validation](https://docs.apifox.com/send-request) |
| API docs | [Docs](crates/wapi-cli/src/docs.rs) · [Editor](crates/wapi-desktop/src/desk/docs/studio.rs) · [Local AI](crates/wapi-desktop/src/desk/docs/editor.rs) | [Docs and publishing](https://learning.postman.com/docs/publishing-your-api/api-documentation-overview) · [Markdown](https://learning.postman.com/docs/publishing-your-api/authoring-your-documentation/) · [Fern](https://learning.postman.com/docs/fern/overview) · [Access](https://buildwithfern.com/learn/docs/security/overview) | [Sites](https://docs.apifox.com/publish-documentation-site) · [Domains](https://docs.apifox.com/custom-domain) · [Export](https://docs.apifox.com/doc-5173639) |
| Import and tests | [CLI](crates/wapi-cli/tests) · [Postman v3](crates/wapi-workspace/src/postman_v3.rs) | [Import](https://learning.postman.com/docs/getting-started/importing-and-exporting/importing-data/) · [HAR](https://learning.postman.com/docs/postman-cli/postman-cli-collections/postman-collection-import/) · [Conversion](https://learning.postman.com/latest-v-12/docs/reference/developer-resources/collection-conversion) · [Scripts](https://learning.postman.com/docs/tests-and-scripts/write-scripts/intro-to-scripts) · [Packages](https://learning.postman.com/latest-v-12/docs/tests-and-scripts/write-scripts/postman-sandbox-reference/pm-require) · [Data](https://learning.postman.com/docs/tests-and-scripts/running-collections/test-data/overview) · [Runner](https://learning.postman.com/docs/tests-and-scripts/running-collections/intro-to-collection-runs/configure-collection-run) · [Reports](https://learning.postman.com/docs/postman-cli/postman-cli-reporters/) · [Monitors](https://learning.postman.com/docs/monitoring-your-api/intro-monitors) | [Import](https://docs.apifox.com/doc-5173624) · [Postman](https://docs.apifox.com/import-postman) · [Cases](https://docs.apifox.com/apifox-basic-concepts) · [Assertions](https://docs.apifox.com/pre-post-processors) · [Scripts](https://docs.apifox.com/scripts) · [Data](https://docs.apifox.com/doc-5635110) · [Scenarios](https://docs.apifox.com/new-test-scenario) · [Reports](https://docs.apifox.com/install-and-run-cli) · [Schedules](https://docs.apifox.com/5635614m0) |
| Mock and load | [Mock](crates/wapi-app/src/mock.rs) · [Load](crates/wapi-app/src/load.rs) | [Mock](https://learning.postman.com/docs/postman-cli/postman-cli-mock/postman-cli-mock-overview/) · [Examples](https://learning.postman.com/docs/design-apis/mock-apis/tutorials/mock-with-examples/) · [Load](https://learning.postman.com/docs/tests-and-scripts/performance-testing/performance-test-configuration) · [Metrics](https://learning.postman.com/docs/tests-and-scripts/performance-testing/performance-test-metrics) | [Mock](https://docs.apifox.com/mock) · [Rules](https://docs.apifox.com/smart-mock) · [Examples](https://docs.apifox.com/5589825m0) · [Load](https://docs.apifox.com/performance-testing) |

## Contributing and license

[Contributing](CONTRIBUTING.md) · [Code of conduct](CODE_OF_CONDUCT.md) · [Changelog](CHANGELOG.md) · [Report a security concern](SECURITY.md#report-a-concern)

Wapi is licensed under the [GNU General Public License, version 3 only](LICENSE) (`GPL-3.0-only`). See [third-party notices](THIRD_PARTY_NOTICES.md).
