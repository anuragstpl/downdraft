#!/usr/bin/env python3
"""Local test server for the Slipstream engine.

Serves one pseudo-random file through several endpoints that mimic real-world servers:

  /file.bin      byte ranges supported, each connection throttled (shows the multi-connection gain)
  /fast.bin      byte ranges supported, no throttle
  /norange.bin   ignores Range (always 200)
  /chunked.bin   no Content-Length, chunked transfer
  /flaky.bin     byte ranges supported, but every connection dies after a few MB
  /limit3.bin    byte ranges supported, at most 3 connections at once (503 otherwise)
  /redirect      302 -> /file.bin
  /named         Content-Disposition with a UTF-8 file name
  /page          an HTML page (what an expired session looks like)
  /cookie.bin    403 unless the request carries Cookie: session=ok

Usage: test_server.py [--port 8765] [--size-mb 64] [--rate-kb 2048]
"""
import argparse, hashlib, os, random, socket, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ap = argparse.ArgumentParser()
ap.add_argument("--port", type=int, default=8765)
ap.add_argument("--size-mb", type=int, default=64)
ap.add_argument("--rate-kb", type=int, default=2048, help="per-connection speed for /file.bin")
args = ap.parse_args()

SIZE = args.size_mb * 1024 * 1024
random.seed(1234)
DATA = random.randbytes(SIZE)
SHA = hashlib.sha256(DATA).hexdigest()
ETAG = '"%s"' % SHA[:16]
live = {"limit3": 0}
lock = threading.Lock()


class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, fmt, *a):
        pass

    def parse_range(self):
        r = self.headers.get("Range")
        if not r or not r.startswith("bytes="):
            return None
        a, _, b = r[6:].partition("-")
        start = int(a) if a else 0
        end = int(b) if b else SIZE - 1
        return start, min(end, SIZE - 1)

    def send_body(self, start, end, rate=None, die_after=None):
        sent, chunk = 0, 64 * 1024
        t0 = time.time()
        pos = start
        try:
            while pos <= end:
                n = min(chunk, end - pos + 1)
                self.wfile.write(DATA[pos:pos + n])
                pos += n
                sent += n
                if die_after and sent >= die_after:
                    self.close_connection = True
                    self.wfile.flush()
                    self.connection.shutdown(socket.SHUT_RDWR)
                    return
                if rate:
                    ahead = sent / rate - (time.time() - t0)
                    if ahead > 0:
                        time.sleep(ahead)
        except (BrokenPipeError, ConnectionResetError, OSError):
            pass

    def ranged(self, rate=None, die_after=None, extra=None):
        rng = self.parse_range()
        if rng:
            start, end = rng
            if start >= SIZE:
                self.send_response(416)
                self.send_header("Content-Range", "bytes */%d" % SIZE)
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
            self.send_response(206)
            self.send_header("Content-Range", "bytes %d-%d/%d" % (start, end, SIZE))
        else:
            start, end = 0, SIZE - 1
            self.send_response(200)
        self.send_header("Content-Length", str(end - start + 1))
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("ETag", ETAG)
        for k, v in (extra or {}).items():
            self.send_header(k, v)
        self.end_headers()
        self.send_body(start, end, rate, die_after)

    def do_GET(self):
        path = self.path.split("?")[0]
        if path == "/sha":
            body = SHA.encode()
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        elif path == "/file.bin":
            self.ranged(rate=args.rate_kb * 1024)
        elif path == "/fast.bin":
            self.ranged()
        elif path == "/flaky.bin":
            self.ranged(rate=4 * 1024 * 1024, die_after=random.randint(2, 5) * 1024 * 1024)
        elif path == "/limit3.bin":
            with lock:
                ok = live["limit3"] < 3
                if ok:
                    live["limit3"] += 1
            if not ok:
                self.send_response(503)
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
            try:
                self.ranged(rate=args.rate_kb * 1024)
            finally:
                with lock:
                    live["limit3"] -= 1
        elif path == "/norange.bin":
            self.send_response(200)
            self.send_header("Content-Length", str(SIZE))
            self.send_header("Content-Type", "application/octet-stream")
            self.end_headers()
            self.send_body(0, SIZE - 1)
        elif path == "/chunked.bin":
            self.send_response(200)
            self.send_header("Transfer-Encoding", "chunked")
            self.send_header("Content-Type", "application/zip")
            self.end_headers()
            try:
                for pos in range(0, SIZE, 256 * 1024):
                    part = DATA[pos:pos + 256 * 1024]
                    self.wfile.write(b"%x\r\n" % len(part) + part + b"\r\n")
                self.wfile.write(b"0\r\n\r\n")
            except OSError:
                pass
        elif path == "/redirect":
            self.send_response(302)
            self.send_header("Location", "/file.bin")
            self.send_header("Content-Length", "0")
            self.end_headers()
        elif path == "/named":
            self.ranged(extra={"Content-Disposition": "attachment; filename=\"fallback.bin\"; filename*=UTF-8''%E0%A4%A8%E0%A4%AE%E0%A4%B8%E0%A5%8D%E0%A4%A4%E0%A5%87%20video.mp4"})
        elif path == "/cookie.bin":
            if "session=ok" in (self.headers.get("Cookie") or ""):
                self.ranged()
            else:
                self.send_response(403)
                self.send_header("Content-Length", "0")
                self.end_headers()
        elif path == "/page":
            body = b"<html><body>Please log in</body></html>"
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        elif path == "/dl.html":
            body = b"""<html><body><h1>Slipstream test page</h1>
<a id="dl" href="/fast.bin" download="browser-test.bin">download</a></body></html>"""
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        else:
            self.send_response(404)
            self.send_header("Content-Length", "0")
            self.end_headers()


class Server(ThreadingHTTPServer):
    daemon_threads = True
    request_queue_size = 128


print("serving %d MB on http://127.0.0.1:%d  sha256=%s" % (args.size_mb, args.port, SHA), flush=True)
Server(("127.0.0.1", args.port), H).serve_forever()
