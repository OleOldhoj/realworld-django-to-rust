"""Replay recorded requests of the original app against another build and compare.

    python3 -I replay.py <recording.jsonl> <target host:port> <report.json> [--times N]

Each recorded request is sent again, in order, to a build started on a fresh copy of the same
database. A case matches when the status, the content type, the headers that carry behaviour
(Allow, Vary, CORS, security headers) and the body are the same. Bodies are compared as bytes
after one normalisation step for values that cannot repeat between two runs: tokens (each must
still be a valid token for the same user), createdAt/updatedAt timestamps (each must keep the
original's format), and slugs given a random suffix by the app. Values the build returns in
their place are mapped back, so later requests use the build's own tokens and slugs.

JSON bodies are also checked to be byte-identical to Python's json.dumps of the same data, which
is what the original's renderer writes (separators, escaping, key order).
"""
import base64, http.client, json, re, sys, time

REC, TARGET, OUT = sys.argv[1], sys.argv[2], sys.argv[3]
host, port = TARGET.split(":")
HEADERS = ["allow", "vary", "access-control-allow-origin", "x-frame-options", "x-content-type-options",
           "referrer-policy", "cross-origin-opener-policy", "content-type"]
JWT = re.compile(r"eyJ[\w-]+\.eyJ[\w-]+\.[\w-]+")
TS = re.compile(r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d{3})?Z$")
SUFFIXED = re.compile(r"^(.*)-[0-9a-f]{8}$")

mapping = {}  # value in the recording -> value from the build


def jwt_payload(tok):
    p = tok.split(".")[1]
    return json.loads(base64.urlsafe_b64decode(p + "=" * (-len(p) % 4)))


def normalize(orig, new, path, notes):
    """Walk both JSON values; return (orig', new') with run-specific values made equal."""
    if isinstance(orig, dict) and isinstance(new, dict):
        if list(orig.keys()) != list(new.keys()):
            return orig, new  # key order or set differs: leave it to fail
        o2, n2 = {}, {}
        for k in orig:
            o2[k], n2[k] = normalize(orig[k], new[k], path + [k], notes)
        return o2, n2
    if isinstance(orig, list) and isinstance(new, list) and len(orig) == len(new):
        pairs = [normalize(a, b, path + [i], notes) for i, (a, b) in enumerate(zip(orig, new))]
        return [p[0] for p in pairs], [p[1] for p in pairs]
    if isinstance(orig, str) and isinstance(new, str) and orig != new:
        key = path[-1] if path else None
        if key == "token" and JWT.fullmatch(orig) and JWT.fullmatch(new):
            po, pn = jwt_payload(orig), jwt_payload(new)
            # Same claims in the same order, same user, and a fresh 300-second lifetime.
            if list(po) == list(pn) and po["user_id"] == pn["user_id"] and po["type"] == pn["type"] \
                    and abs(pn["exp"] - time.time() - 300) < 5:
                mapping[orig] = new
                return "<token>", "<token>"
        if key in ("createdAt", "updatedAt") and TS.match(orig) and TS.match(new):
            return "<time>", "<time>"
        if key == "slug":
            mo, mn = SUFFIXED.match(orig), SUFFIXED.match(new)
            if mo and mn and mo.group(1) == mn.group(1):
                mapping[orig] = new
                return "<slug>", "<slug>"
    return orig, new


def substitute(s):
    for old, new in sorted(mapping.items(), key=lambda kv: -len(kv[0])):
        s = s.replace(old, new)
    return s


def send(method, path, headers, body):
    c = http.client.HTTPConnection(host, int(port), timeout=60)
    t0 = time.perf_counter()
    c.request(method, path, body=body.encode() if body else None, headers=headers)
    r = c.getresponse()
    data = r.read()
    ms = (time.perf_counter() - t0) * 1000
    hdrs = {k.lower(): v for k, v in r.getheaders()}
    c.close()
    return r.status, hdrs, data.decode("utf-8", "replace"), ms


rows = [json.loads(l) for l in open(REC)]
results, passed = [], 0
for row in rows:
    headers = {k: substitute(v) for k, v in row["headers"].items()}
    path, body = substitute(row["path"]), substitute(row["body"])
    status, hdrs, rbody, ms = send(row["method"], path, headers, body)
    rec_h = {k.lower(): v for k, v in row["resp_headers"]}
    diffs = []
    if status != row["status"]:
        diffs.append(f"status {row['status']} -> {status}")
    for h in HEADERS:
        if rec_h.get(h) != hdrs.get(h):
            diffs.append(f"header {h}: {rec_h.get(h)!r} -> {hdrs.get(h)!r}")
    ob = row["resp_body"]
    if "json" in rec_h.get("content-type", "") and ob:
        try:
            oj, nj = json.loads(ob), json.loads(rbody)
            if json.dumps(nj) != rbody:
                diffs.append("body bytes are not what Python's json.dumps writes")
            on, nn = normalize(oj, nj, [], {})
            if json.dumps(on) != json.dumps(nn):
                diffs.append(f"body: {json.dumps(on)[:400]} -> {json.dumps(nn)[:400]}")
        except ValueError:
            diffs.append(f"body not JSON: {rbody[:200]!r}")
    elif ob != rbody:
        diffs.append(f"body: {ob[:200]!r} -> {rbody[:200]!r}")
    ok = not diffs
    passed += ok
    results.append({"seq": row["seq"], "method": row["method"], "path": row["path"], "status": row["status"],
                    "ok": ok, "diffs": diffs, "ms_original": row.get("ms"), "ms_build": round(ms, 2)})
    if not ok:
        print(f"#{row['seq']} {row['method']} {row['path']}\n   " + "\n   ".join(diffs))

json.dump({"passed": passed, "total": len(rows), "cases": results}, open(OUT, "w"), indent=1)
print(f"\n{passed}/{len(rows)} recorded cases matched")
sys.exit(0 if passed == len(rows) else 1)
