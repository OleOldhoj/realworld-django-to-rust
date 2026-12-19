"""Recording reverse proxy: forwards every request to UPSTREAM and appends the full
request/response pair to OUT (JSONL). Used to record the original app's real traffic."""
import http.client, json, sys, time
from http.server import BaseHTTPRequestHandler, HTTPServer

LISTEN, UPSTREAM, OUT = int(sys.argv[1]), sys.argv[2], sys.argv[3]
uh, up = UPSTREAM.split(":")
seq = 0

class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *a): pass
    def handle_one(self):
        global seq
        n = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(n) if n else b""
        hdrs = {k: v for k, v in self.headers.items() if k.lower() not in ("host", "connection")}
        c = http.client.HTTPConnection(uh, int(up), timeout=60)
        t0 = time.perf_counter()
        c.request(self.command, self.path, body=body or None, headers=hdrs)
        r = c.getresponse(); rb = r.read(); ms = (time.perf_counter() - t0) * 1000
        rh = [(k, v) for k, v in r.getheaders()]
        seq += 1
        with open(OUT, "a") as f:
            f.write(json.dumps({"seq": seq, "method": self.command, "path": self.path,
                "headers": {k: v for k, v in hdrs.items() if k.lower() in ("authorization", "content-type")},
                "body": body.decode("utf-8", "replace"), "status": r.status,
                "resp_headers": rh, "resp_body": rb.decode("utf-8", "replace"), "ms": round(ms, 2)}) + "\n")
        self.send_response_only(r.status)
        for k, v in rh:
            if k.lower() not in ("connection", "transfer-encoding", "server", "date"):
                self.send_header(k, v)
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(rb)
        self.close_connection = True
    do_GET = do_POST = do_PUT = do_DELETE = do_PATCH = handle_one

HTTPServer(("127.0.0.1", LISTEN), H).serve_forever()
