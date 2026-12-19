"""Benchmark the original and the build on the same routes and the same database.

    python3 -I bench.py <out.json> [seconds per run] [rounds]

Each route is run with ApacheBench (32 concurrent clients, no keep-alive, so every request is a
new connection as it is behind most proxies), alternating the two apps in every round so load
from other processes hits both alike. Reported: median over rounds of requests per second and of
the 50/95/99th percentile latency, failed or non-2xx responses, and resident memory of all the
app's processes (idle before the runs, peak while they run).
"""
import json, os, re, statistics, subprocess, sys, threading, time, urllib.request

OUT = sys.argv[1]
SECS = int(sys.argv[2]) if len(sys.argv) > 2 else 10
ROUNDS = int(sys.argv[3]) if len(sys.argv) > 3 else 3
APPS = {"django": (os.environ.get("DJANGO_ADDR", "127.0.0.1:8611"), os.environ.get("DJANGO_PID", "/tmp/rw-bench-django.pid")),
        "rust": (os.environ.get("RUST_ADDR", "127.0.0.1:8612"), None)}
ROUTES = [
    ("Article list (home page)", "/api/articles"),
    ("Articles by tag", "/api/articles?tag=tag3"),
    ("Single article", "/api/articles/article-number-5"),
    ("Comments on an article", "/api/articles/article-number-5/comments"),
    ("Profile", "/api/profiles/user7"),
    ("Tags", "/api/tags"),
    ("Personal feed (signed in)", "/api/articles/feed"),
]


def pids(app):
    if app == "rust":
        out = subprocess.run(["pgrep", "-f", os.environ.get("RUST_PGREP", "realworld-rust$")], capture_output=True, text=True).stdout
        return [int(p) for p in out.split()]
    master = int(open(APPS[app][1]).read().strip())
    kids = subprocess.run(["pgrep", "-P", str(master)], capture_output=True, text=True).stdout.split()
    return [master] + [int(k) for k in kids]


def rss_mb(app):
    total = 0
    for p in pids(app):
        try:
            for line in open(f"/proc/{p}/status"):
                if line.startswith("VmRSS:"):
                    total += int(line.split()[1])
        except FileNotFoundError:
            pass
    return total / 1024


def token(app):
    body = json.dumps({"user": {"email": "user1@example.com", "password": "password123"}}).encode()
    req = urllib.request.Request(f"http://{APPS[app][0]}/api/users/login", data=body, headers={"Content-Type": "application/json"})
    return json.load(urllib.request.urlopen(req))["user"]["token"]


def ab(app, path, auth):
    cmd = ["ab", "-q", "-c", "32", "-t", str(SECS), "-n", "10000000", "-s", "30"]
    if auth:
        cmd += ["-H", f"Authorization: Token {token(app)}"]
    cmd.append(f"http://{APPS[app][0]}{path}")
    peak = [0.0]
    stop = threading.Event()

    def sample():
        while not stop.is_set():
            peak[0] = max(peak[0], rss_mb(app))
            time.sleep(0.25)

    t = threading.Thread(target=sample)
    t.start()
    out = subprocess.run(cmd, capture_output=True, text=True).stdout
    stop.set()
    t.join()
    num = lambda pat: float(re.search(pat, out).group(1)) if re.search(pat, out) else 0.0
    return {
        "rps": num(r"Requests per second:\s+([\d.]+)"),
        "p50": num(r"\n\s+50%\s+(\d+)"), "p95": num(r"\n\s+95%\s+(\d+)"), "p99": num(r"\n\s+99%\s+(\d+)"),
        "complete": int(num(r"Complete requests:\s+(\d+)")),
        "failed": int(num(r"Failed requests:\s+(\d+)")) + int(num(r"Non-2xx responses:\s+(\d+)")),
        "peak_mb": round(peak[0], 1),
    }


results = {"seconds_per_run": SECS, "rounds": ROUNDS, "concurrency": 32,
           "idle_mb": {a: round(rss_mb(a), 1) for a in APPS}, "routes": []}
print("idle memory (MB):", results["idle_mb"], flush=True)
for name, path in ROUTES:
    runs = {a: [] for a in APPS}
    for r in range(ROUNDS):
        order = ["django", "rust"] if r % 2 == 0 else ["rust", "django"]
        for app in order:
            runs[app].append(ab(app, path, "feed" in path))
    med = {a: {k: statistics.median(x[k] for x in runs[a]) for k in ("rps", "p50", "p95", "p99", "peak_mb")} for a in APPS}
    for a in APPS:
        med[a]["failed"] = sum(x["failed"] for x in runs[a])
        med[a]["complete"] = sum(x["complete"] for x in runs[a])
    results["routes"].append({"name": name, "path": path, "median": med, "runs": runs})
    d, r_ = med["django"], med["rust"]
    print(f"{name:28s} django {d['rps']:8.1f} rps p50 {d['p50']:5.0f}ms p99 {d['p99']:5.0f}ms | "
          f"rust {r_['rps']:8.1f} rps p50 {r_['p50']:5.0f}ms p99 {r_['p99']:5.0f}ms | x{r_['rps'] / max(d['rps'], 0.1):.1f} "
          f"| failed {d['failed']}/{r_['failed']}", flush=True)
results["peak_mb"] = {a: max(r["median"][a]["peak_mb"] for r in results["routes"]) for a in APPS}
results["load_average"] = open("/proc/loadavg").read().split()[:3]
json.dump(results, open(OUT, "w"), indent=1)
print("peak memory (MB):", results["peak_mb"], "load average:", results["load_average"])
