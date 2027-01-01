"""在 macOS 上依次测量三款 CLI。只向回环地址发送合成请求，输出不含本机路径。"""
import argparse
import http.server
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time

WINGAPI = Path(__file__).resolve().parents[1] / "target/release/wingapi"
CLIENTS = ["WingApi", "Postman", "Apifox"]
SCENARIOS = {"single": 1, "delay": 20, "catalog": 1000}


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def do_GET(self):
        self.server.received.append(self.path)
        if self.path == "/delay":
            time.sleep(0.05)
        body = b'{"code":0,"value":"sample42"}'
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def prepare(root, origin, scenario, count):
    folder = root / scenario
    ops = folder / "services/lab"
    ops.mkdir(parents=True)
    manifest = dict(kind="Project", format=1, id="project_lab", name="lab", minWriter="0.1.0",
                    services=[dict(id="lab", name="lab", baseUrl=origin)])
    (folder / "wingapi.yaml").write_text(json.dumps(manifest))
    paths = [f"/books/{i}" for i in range(count)] if scenario == "catalog" else ["/" + scenario]
    repeat = count // len(paths)
    items, ids = [], []
    for i, path in enumerate(paths):
        key = f"op_{i:04d}"
        ids.append(dict(id=key))
        op = dict(kind="Operation", format=1, id=key, name=key, service="lab", protocol="http",
                  request=dict(method="GET", path=path))
        (ops / (key + ".yaml")).write_text(json.dumps(op))
        items.append(dict(name=key, request=dict(method="GET", url=origin + path)))
    info = dict(name=scenario, schema="https://schema.getpostman.com/json/collection/v2.1.0/collection.json")
    collection = dict(info=info, item=[dict(name="lab", item=items)])
    pm = folder / "postman.json"
    pm.write_text(json.dumps(collection))
    for item in items:
        item["metaInfo"] = dict(type="request")
    fox = folder / "lab.apifox-cli.json"
    fox.write_text(json.dumps(dict(apifoxCli="1.1", **collection)))
    cmd = [WINGAPI, "--project", folder, "ai", "batch", "-", "--allow-collection", "lab",
           "--allow-origin", origin, "--max-runs", str(count)]
    args = ["-n", str(repeat), "--silent"]
    return paths * repeat, {
        "WingApi": (cmd, json.dumps(dict(parallel=1, requests=ids * repeat)).encode()),
        "Postman": (["postman", "collection", "run", pm, *args], b""),
        "Apifox": (["apifox", "run", fox, *args], b""),
    }


def compare(clients):
    results = {}
    with tempfile.TemporaryDirectory() as tmp, http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        origin = f"http://127.0.0.1:{server.server_port}"
        threading.Thread(target=server.serve_forever, daemon=True).start()
        env = dict(os.environ, NO_PROXY="127.0.0.1", no_proxy="127.0.0.1", LC_ALL="C")
        for scenario, count in SCENARIOS.items():
            paths, commands = prepare(Path(tmp), origin, scenario, count)
            samples = {c: [] for c in clients}
            for i in range(4):
                offset = i % len(clients)
                for name in clients[offset:] + clients[:offset]:
                    cmd, payload = commands[name]
                    server.received = []
                    if scenario == "catalog":
                        cmd = ["/usr/bin/time", "-l", *cmd]
                    start = time.perf_counter()
                    result = subprocess.run(cmd, input=payload, capture_output=True, cwd=tmp, env=env, timeout=120)
                    ms = round((time.perf_counter() - start) * 1000, 2)
                    if result.returncode or server.received != paths:
                        raise RuntimeError(name, scenario, result.returncode, len(server.received))
                    if name == "WingApi":
                        value = json.loads(result.stdout)
                        if value["finished"] != count or value["failed"]:
                            raise RuntimeError(scenario)
                    if i == 0:
                        continue
                    row = dict(ms=ms, received=len(paths))
                    if scenario == "catalog":
                        row["peakRssBytes"] = next(int(line.split()[0]) for line in result.stderr.splitlines()
                                                   if b"maximum resident set size" in line)
                    samples[name].append(row)
            results[scenario] = samples
        server.shutdown()
    return results


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--clients", nargs="+", choices=CLIENTS, default=CLIENTS)
    args = parser.parse_args()
    print(json.dumps(compare(args.clients), indent=2))
