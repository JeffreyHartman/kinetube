"""kinetube's lookup helper (ADR 0006), embedded in the kine binary.

Runs on the helper venv: python -I -c <this> <browser>. Imports yt_dlp and
reads the browser cookies once, then answers JSON-line lookups on stdin and
stdout, one forked child per lookup. The protocol is described in
src/helper.rs.

The parent must stay single-threaded, or fork may deadlock a child: never
run yt-dlp verbose here, and never read `ydl.proxies` (macOS's proxy lookup
starts threads). Each child does both itself after the fork.
"""

import json
import os
import pickle
import selectors
import signal
import sys
import time


def main():
    browser = sys.argv[1]
    import yt_dlp

    # The same options the folder build gets from kine's arguments, and
    # from any yt-dlp config file.
    opts = yt_dlp.parse_options([
        "--cookies-from-browser", browser,
        "--no-playlist", "--no-check-formats", "--no-warnings",
        "--simulate", "--quiet", "--no-color",
    ]).ydl_opts
    opts["logger"] = Quiet()
    reuse_preprocessed_player()
    ydl = yt_dlp.YoutubeDL(opts)
    ydl.cookiejar  # read the cookies now, once, not in every child
    send({"ready": True, "yt_dlp": yt_dlp.version.__version__})
    serve(ydl)


def reuse_preprocessed_player():
    """Cache the player JS that deno has preprocessed, so the next lookup
    skips parsing it again (~1 s). yt-dlp ships this off because it never
    deletes the ~4 MB files; kine keeps only the newest at helper start.

    Also logs how long each lookup spends on the JS challenge to kine's
    debug log file, to show what the cache saves.
    """
    try:
        from yt_dlp.extractor.youtube.jsc._builtin.ejs import EJSBaseJCP
    except ImportError:  # moved in a newer yt-dlp: look up without it
        return

    EJSBaseJCP._ENABLE_PREPROCESSED_PLAYER_CACHE = True
    solve = EJSBaseJCP._real_bulk_solve

    def timed(self, requests):
        started = time.monotonic()
        try:
            yield from solve(self, requests)
        finally:
            log(f"helper {VIDEO}: JS challenge {time.monotonic() - started:.2f}s")

    EJSBaseJCP._real_bulk_solve = timed


VIDEO = "?"  # the Video ID a lookup child is looking up


def log(line):
    """Append one line to kine's debug log file, in its format."""
    cache = os.environ.get("XDG_CACHE_HOME") or os.path.expanduser("~/.cache")
    now = time.time() % 86400
    stamp = f"{int(now // 3600):02}:{int(now % 3600 // 60):02}:{now % 60:06.3f}Z"
    try:
        with open(os.path.join(cache, "kinetube", "kinetube.log"), "a") as f:
            f.write(f"{stamp} {line}\n")
    except OSError:
        pass


class Quiet:
    """yt-dlp's messages. Errors come back as the lookup's exception."""

    def debug(self, msg):
        pass

    info = warning = error = debug


def send(head, body=b""):
    out = sys.stdout.buffer
    out.write(json.dumps(head).encode() + b"\n" + body)
    out.flush()


def serve(ydl):
    sel = selectors.DefaultSelector()
    sel.register(0, selectors.EVENT_READ)
    jobs = {}  # request id -> {"pid", "fd", "out"}
    pending = b""
    while True:
        for key, _ in sel.select():
            if key.fd == 0:
                chunk = os.read(0, 1 << 16)
                if not chunk:  # kine has gone
                    for job in jobs.values():
                        kill(job)
                    return
                pending += chunk
                while b"\n" in pending:
                    line, pending = pending.split(b"\n", 1)
                    if line.strip():
                        handle(json.loads(line), ydl, sel, jobs)
            else:
                rid = key.data
                job = jobs.get(rid)
                if job is None:  # cancelled earlier in this round
                    continue
                chunk = os.read(job["fd"], 1 << 16)
                if chunk:
                    job["out"].append(chunk)
                    continue
                del jobs[rid]
                sel.unregister(job["fd"])
                os.close(job["fd"])
                _, status = os.waitpid(job["pid"], 0)
                if rid == COOKIES:
                    cookies_read(ydl, job)
                else:
                    answer(rid, b"".join(job["out"]), status)
                    read_cookies_again(ydl, sel, jobs)


def handle(msg, ydl, sel, jobs):
    if "cancel" in msg:
        job = jobs.pop(msg["cancel"], None)
        if job:
            sel.unregister(job["fd"])
            kill(job)
        return
    r, w = os.pipe()
    pid = os.fork()
    if pid == 0:
        os.close(r)
        child(ydl, msg, w)
    os.close(w)
    try:
        os.setpgid(pid, pid)
    except OSError:
        pass  # the child did it first
    jobs[msg["id"]] = {"pid": pid, "fd": r, "out": []}
    sel.register(r, selectors.EVENT_READ, msg["id"])


# The cookie read's key in `jobs`; lookup ids are numbers.
COOKIES = "cookies"


def read_cookies_again(ydl, sel, jobs):
    """YouTube rotates login cookies during a long run, and a child's
    updates die with it. So after each lookup, a forked child reads the
    browser cookies again (Safari: ~0.2 s) and hands them back. The parent
    never waits for it: a lookup asked meanwhile forks at once with the
    cookies it has. A fork, not a thread, keeps the parent single-threaded.
    """
    if COOKIES in jobs:
        return  # a read is running; it is as fresh as this one would be
    r, w = os.pipe()
    pid = os.fork()
    if pid == 0:
        os.close(r)
        try:
            os.setpgid(0, 0)
            null = os.open(os.devnull, os.O_RDWR)
            os.dup2(null, 0)
            os.dup2(null, 1)
            signal.signal(signal.SIGINT, signal.SIG_DFL)
            os.nice(10)
            ydl.__dict__.pop("cookiejar", None)
            out = b"ok\n" + pickle.dumps(list(ydl.cookiejar))
        except BaseException as e:  # noqa: BLE001
            out = b"err\n" + first_line(e).encode()
        write_all(w, out)
        os._exit(0)
    os.close(w)
    try:
        os.setpgid(pid, pid)
    except OSError:
        pass  # the child did it first
    jobs[COOKIES] = {"pid": pid, "fd": r, "out": [], "started": time.monotonic()}
    sel.register(r, selectors.EVENT_READ, COOKIES)


def cookies_read(ydl, job):
    """Use the cookies a read handed back, or keep the old ones."""
    secs = time.monotonic() - job["started"]
    kind, _, body = b"".join(job["out"]).partition(b"\n")
    try:
        if kind != b"ok":
            raise RuntimeError(body.decode(errors="replace") or "the cookie read exited")
        cookies = pickle.loads(body)
        jar = type(ydl.cookiejar)()
        for cookie in cookies:
            jar.set_cookie(cookie)
    except Exception as e:  # noqa: BLE001
        send({"warn": f"helper cookie read failed in {secs:.2f}s, keeping the old cookies: {first_line(e)}"})
        return
    ydl.__dict__["cookiejar"] = jar
    send({"log": f"helper cookies read again in {secs:.2f}s, {len(cookies)} cookies"})


def first_line(e):
    text = str(e).strip().splitlines()[:1] or [type(e).__name__]
    return text[0].removeprefix("ERROR: ")


def write_all(fd, data):
    view = memoryview(data)
    while view:
        view = view[os.write(fd, view):]


def kill(job):
    """Kill a child and whatever it started (deno)."""
    try:
        os.killpg(job["pid"], signal.SIGKILL)
    except OSError:
        pass
    os.close(job["fd"])
    os.waitpid(job["pid"], 0)


def answer(rid, out, status):
    kind, _, body = out.partition(b"\n")
    if kind == b"ok":
        send({"id": rid, "bytes": len(body)}, body)
    elif kind == b"err":
        send({"id": rid, "error": body.decode(errors="replace")})
    else:
        send({"id": rid, "error": f"the lookup child exited with status {status}"})


def child(ydl, msg, w):
    try:
        # Its own process group, so a cancel kills deno too.
        os.setpgid(0, 0)
        null = os.open(os.devnull, os.O_RDWR)
        os.dup2(null, 0)
        os.dup2(null, 1)
        signal.signal(signal.SIGINT, signal.SIG_DFL)
        if msg.get("prefetch"):
            os.nice(10)
        if msg.get("clients"):
            ydl.params["extractor_args"] = {
                **ydl.params.get("extractor_args", {}),
                "youtube": {"player_client": msg["clients"].split(",")},
            }
        global VIDEO
        VIDEO = msg["video"]
        url = f"https://www.youtube.com/watch?v={msg['video']}"
        info = ydl.extract_info(url, download=False)
        out = b"ok\n" + json.dumps(ydl.sanitize_info(info)).encode()
    except BaseException as e:  # noqa: BLE001
        text = str(e).strip().splitlines()[:1] or ["lookup failed"]
        out = b"err\n" + text[0].removeprefix("ERROR: ").encode()
    view = memoryview(out)
    while view:
        view = view[os.write(w, view):]
    os._exit(0)


if __name__ == "__main__":
    main()
