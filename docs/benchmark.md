# Desktop memory and CLI performance

These are two separate experiments on a single macOS arm64 machine. The desktop experiment used installed applications and their existing local profiles. The CLI experiment used generated collections and one loopback server. All values below are medians unless otherwise stated. Lower values indicate less memory or elapsed time.

[Desktop samples](measurements/desktop.csv) · [CLI samples](measurements/cli.json) · [Desktop script](../scripts/bench-desktop.swift) · [CLI script](../scripts/bench-cli.py)

## Desktop with windows minimized

| Installed app | Physical footprint | Range | Processes | App on disk |
| --- | ---: | ---: | ---: | ---: |
| WingApi 0.1.4 | **27.50 MiB** | 27.47–27.53 MiB | 1 | 37.2 MiB |
| Postman 12.42.3 | 617.76 MiB | 617.76–617.79 MiB | 4 | 478.8 MiB |
| Apifox 2.8.53 | 875.47 MiB | 875.47–875.47 MiB | 11 | 734.6 MiB |

WingApi's median was 95.5% below Postman's and 96.9% below Apifox's in this session. Each app had one standard window. WingApi was restarted after installation. Postman and Apifox were already running. All three used their existing profiles. The script checks window state without inspecting account details or the open project. Workspaces, cached data and background activity can differ. These samples describe a single session per app. They do not measure launch speed, foreground interaction or a controlled same-project workload.

### Repeat on macOS

Open one instance of each app with your regular profile. Allow Accessibility access for the terminal if required to check window state. Leave the windows minimized until the script exits.

```sh
swift scripts/bench-desktop.swift --minimize
du -sk /Applications/WingApi.app /Applications/Postman.app /Applications/Apifox.app
```

- The script checks every standard window through macOS Accessibility before each sample. It stops if a window is missing or restored. The table uses one complete series at 30, 40, 50, 60, 70, 80 and 90 seconds.
- Each sample sums `ri_phys_footprint` from `proc_pid_rusage` for the app and its descendants. It excludes unrelated system services. Divide bytes by 1,048,576 to get MiB.
- Disk space is the installed app bundle's allocated size from `du -sk` divided by 1,024. It excludes user data. It differs from the compressed download size.

## CLI from launch through exit

| CLI workload | WingApi 0.1.4 | Postman CLI 1.41.0 | Apifox CLI 2.2.4 |
| --- | ---: | ---: | ---: |
| One local GET | **13.50 ms** | 2,286.59 ms | 3,136.87 ms |
| 20 GETs with 50 ms of server delay each | **1,086.98 ms** | 3,468.02 ms | 3,123.37 ms |
| 1,000 GETs to distinct paths | **366.42 ms** | 11,419.89 ms | 12,956.24 ms |
| Peak RSS during the 1,000-request run | **15.1 MiB** | 510.7 MiB | 570.0 MiB |

### Variation across runs

The ranges below include all three measured runs for each client, excluding the warm-up. A single GET is particularly sensitive to process startup and other per-run overhead.

| CLI | One GET | 20 delayed GETs | 1,000 distinct GETs |
| --- | ---: | ---: | ---: |
| WingApi | 13.40–13.57 ms | 1.086–1.091 s | 0.366–0.367 s |
| Postman | 1,812.97–2,392.07 ms | 3.037–3.596 s | 10.799–12.029 s |
| Apifox | 3,129.61–3,146.14 ms | 3.122–3.141 s | 12.948–12.980 s |

### Repeat on macOS

Build from the repository root with Rust and Python 3. Install the CLIs you intend to compare on your PATH. The script uses their normal settings. Check each client's account and reporting preferences before running.

```sh
python3 scripts/release_build.py
python3 scripts/bench-cli.py --clients WingApi Postman Apifox
```

Postman CLI used an authenticated local profile. Verify that the selected clients can run a local collection before benchmarking. Each client must exit successfully and the server must receive the exact expected sequence of request paths. WingApi's completed and failed counts are also checked.

1. Generate native project files before timing. WingApi reads a local YAML project and a batch plan on stdin. Postman reads a local Collection v2.1 JSON file. Apifox reads a local CLI collection. All three use sequential GET requests, no scripts or assertions, and the same small JSON response over HTTP/1.1 on `127.0.0.1`.
2. Run one warm-up per client per workload, then three measured rounds with rotating client order. Each run starts a fresh CLI process. The delayed case repeats a single endpoint 20 times. The catalog case visits 1,000 separate paths once each.
3. Measure wall time with `time.perf_counter()`, including startup, project parsing, requests, output handling and shutdown. For the catalog case also record maximum resident set size from macOS `/usr/bin/time -l`. That metric differs from the summed desktop footprint.

WingApi uses `ai batch` with parallelism set to one and a scoped local origin. Postman uses `collection run` and Apifox uses `run`, both with `--silent`. The runners differ in file format, reporting and background work. The API workload is local, but a CLI may contact its own services. The measurement covers complete commands. HTTP latency and maximum throughput require separate tests. For example, the delayed workload spends at least one second waiting for the server.
