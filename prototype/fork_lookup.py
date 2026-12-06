"""Throwaway probe for issue #19: is a Stream lookup in a forked child of a
warm yt-dlp process fast and safe on macOS?

The parent imports yt_dlp, turns on the preprocessed player cache and reads
the browser cookies once. Then, per round, it forks one child per Video ID
(all at once with --together, else one after another). Each child extracts
with check_formats off and the web_embedded,tv_samsung clients, writes the
-J JSON back over a pipe and exits. The parent prints the wall time from
fork to the last byte of JSON, and re-reads the cookies after each round,
as the helper in ADR 0006 would.

Run with the helper venv, PATH including ~/.local/bin (deno):

    PATH=$HOME/.local/bin:$PATH ~/.local/opt/kine-helper/bin/python -W default \
        prototype/fork_lookup.py --rounds 3 [--together] 6vFeAxg0ixY dQw4w9WgXcQ
"""

import argparse
import json
import os
import sys
import time

T0 = time.time()
import yt_dlp  # noqa: E402
from yt_dlp.extractor.youtube.jsc._builtin.ejs import EJSBaseJCP  # noqa: E402

T_IMPORT = time.time() - T0
EJSBaseJCP._ENABLE_PREPROCESSED_PLAYER_CACHE = True


class Log:
    """Keeps the debug lines a child needs to answer: did it read cookies
    again, and did deno run?"""

    def __init__(self):
        self.lines = []

    def debug(self, m):
        self.lines.append(m)

    info = warning = debug

    def error(self, m):
        self.lines.append(m)
        print(f"[{os.getpid()}] {m}", file=sys.stderr, flush=True)


def os_threads():
    import subprocess
    out = subprocess.run(["ps", "-M", str(os.getpid())], capture_output=True, text=True).stdout
    return out.count("\n") - 1


def child(ydl, log, vid, w):
    t = time.time()
    log.lines.clear()
    try:
        info = ydl.extract_info(f"https://www.youtube.com/watch?v={vid}", download=False)
        out = json.dumps(ydl.sanitize_info(info))
        err = None
    except Exception as e:  # noqa: BLE001
        out, err = None, str(e)
    took = time.time() - t
    fmts = sorted({f["format_id"] for f in json.loads(out)["formats"]}) if out else []
    meta = {
        "vid": vid,
        "child_s": round(took, 2),
        "error": err,
        "cookies_in_child": len(ydl.cookiejar),
        "login_cookie_in_child": any(c.name == "SAPISID" and "youtube" in c.domain for c in ydl.cookiejar),
        "reread_cookies": any("Extracting cookies" in l for l in log.lines),
        "deno": any("deno" in l.lower() for l in log.lines),
        "jsc_lines": [l[:160] for l in log.lines if "jsc" in l.lower() or "deno" in l.lower()][:6],
        "formats": fmts,
    }
    os.write(w, (json.dumps(meta) + "\n").encode())
    if out:
        os.write(w, out.encode())
    os.close(w)
    os._exit(0)


def fork_one(ydl, log, vid):
    r, w = os.pipe()
    t = time.time()
    pid = os.fork()
    if pid == 0:
        os.close(r)
        child(ydl, log, vid, w)
    os.close(w)
    return {"vid": vid, "pid": pid, "r": r, "t": t}


def collect(job):
    chunks = []
    while chunk := os.read(job["r"], 1 << 16):
        chunks.append(chunk)
    os.close(job["r"])
    _, status = os.waitpid(job["pid"], 0)
    total = time.time() - job["t"]
    data = b"".join(chunks)
    head, _, body = data.partition(b"\n")
    meta = json.loads(head) if head else {"vid": job["vid"], "error": "no reply"}
    meta.update(wall_s=round(total, 2), json_bytes=len(body), exit=status)
    return meta


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("ids", nargs="+")
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--together", action="store_true", help="fork all IDs at once")
    ap.add_argument("--verbose", action="store_true", help="yt-dlp verbose (also calls getproxies in the parent)")
    ap.add_argument("--warm-proxies", action="store_true", help="compute ydl.proxies in the parent before forking")
    ap.add_argument("--browser", default=os.environ.get("KINE_BROWSER", "safari"))
    a = ap.parse_args()

    log = Log()
    opts = {
        "logger": log,
        "verbose": a.verbose,
        "cookiesfrombrowser": (a.browser,),
        "check_formats": False,
        "noplaylist": True,
        "simulate": True,
        "extractor_args": {"youtube": {"player_client": ["web_embedded", "tv_samsung"]}},
    }
    t = time.time()
    ydl = yt_dlp.YoutubeDL(opts)
    n = len(ydl.cookiejar)
    if a.warm_proxies:
        ydl.proxies
    print(json.dumps({
        "parent": os.getpid(), "yt_dlp": yt_dlp.version.__version__,
        "import_s": round(T_IMPORT, 2), "ydl_and_cookies_s": round(time.time() - t, 2), "cookies": n,
        "os_threads": os_threads(),
        "OBJC_DISABLE_INITIALIZE_FORK_SAFETY": os.environ.get("OBJC_DISABLE_INITIALIZE_FORK_SAFETY"),
    }), flush=True)

    for rnd in range(a.rounds):
        if a.together:
            jobs = [fork_one(ydl, log, v) for v in a.ids]
            results = [collect(j) for j in jobs]
        else:
            results = [collect(fork_one(ydl, log, v)) for v in a.ids]
        for m in results:
            m["round"] = rnd
            m["together"] = a.together
            print(json.dumps(m), flush=True)
        # Re-read cookies after the children end, off the play path.
        t = time.time()
        ydl.__dict__.pop("cookiejar", None)
        n = len(ydl.cookiejar)
        print(json.dumps({"reread_cookies_s": round(time.time() - t, 2), "cookies": n}), flush=True)


if __name__ == "__main__":
    main()
