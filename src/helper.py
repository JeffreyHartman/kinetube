"""kinetube's lookup helper (ADR 0006), embedded in the kine binary.

Runs on the helper venv: python -I -c <this> <browser> <yt-dlp options>.
Imports yt_dlp and reads the browser cookies once, then answers JSON-line
lookups on stdin and stdout, one forked child per lookup. The protocol is
described in src/helper.rs.

The parent must stay single-threaded, or fork may deadlock a child: never
run yt-dlp verbose here, and never read `ydl.proxies` (macOS's proxy lookup
starts threads). Each child does both itself after the fork.

Every child dies with the helper, however the helper ends: each watches a
pipe only the helper holds open (`die_with_helper`).
"""

import inspect
import json
import os
import pickle
import selectors
import signal
import sys
import threading
import time


def main():
    browser, options = sys.argv[1], sys.argv[2:]
    import yt_dlp

    # kine passes the lookup options it also gives the folder build
    # (ytdlp::LOOKUP_OPTIONS); the rest is what the folder build gets from
    # kine's `run` and what keeps the helper quiet. Any yt-dlp config file
    # applies too.
    opts = yt_dlp.parse_options([
        "--cookies-from-browser", browser, "--no-warnings", *options,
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

    Also notes how long each lookup spends on the JS challenge, to show
    what the cache saves. Both fail soft: a newer yt-dlp that has moved or
    renamed them looks up without them.
    """
    try:
        from yt_dlp.extractor.youtube.jsc._builtin.ejs import EJSBaseJCP
    except ImportError:
        return

    EJSBaseJCP._ENABLE_PREPROCESSED_PLAYER_CACHE = True
    solve = getattr(EJSBaseJCP, "_real_bulk_solve", None)
    if not inspect.isgeneratorfunction(solve):
        return

    def timed(self, requests):
        started = time.monotonic()
        try:
            yield from solve(self, requests)
        finally:
            NOTES.append(f"helper {VIDEO}: JS challenge {time.monotonic() - started:.2f}s")

    EJSBaseJCP._real_bulk_solve = timed


VIDEO = "?"  # the Video ID a lookup child is looking up
NOTES = []  # a lookup child's lines for kine's debug log, sent with its answer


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
    global LIFE
    LIFE = os.pipe()
    sel = selectors.DefaultSelector()
    sel.register(0, selectors.EVENT_READ)
    jobs = {}  # request id or COOKIES -> {"pid", "fd", "out"}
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
                    cookies_read(ydl, job, status)
                else:
                    answer(rid, b"".join(job["out"]), status)
                    read_cookies_again(ydl, sel, jobs)


def handle(msg, ydl, sel, jobs):
    if "cancel" in msg:
        job = jobs.pop(msg["cancel"], None)
        if job:
            sel.unregister(job["fd"])
            kill(job)
            read_cookies_again(ydl, sel, jobs)
        return
    start(jobs, sel, msg["id"], lambda: look_up(ydl, msg), nice=msg.get("prefetch"))


# The read end and write end of a pipe only the helper parent holds open.
LIFE = None


def start(jobs, sel, key, work, nice):
    """Fork a child that runs `work` (which returns its output: a JSON head
    line, then a body) and hands the output back over a pipe. The child is
    in its own process group, so killing it kills what it started (deno),
    and it dies with the helper."""
    r, w = os.pipe()
    pid = os.fork()
    if pid == 0:
        try:
            os.close(r)
            os.setpgid(0, 0)
            die_with_helper()
            null = os.open(os.devnull, os.O_RDWR)
            os.dup2(null, 0)
            os.dup2(null, 1)
            signal.signal(signal.SIGINT, signal.SIG_DFL)
            if nice:
                os.nice(10)
            out = work()
        except BaseException as e:  # noqa: BLE001
            out = head({"error": first_line(e)})
        try:
            write_all(w, out)
        finally:
            os._exit(0)
    os.close(w)
    try:
        os.setpgid(pid, pid)
    except OSError:
        pass  # the child did it first
    jobs[key] = {"pid": pid, "fd": r, "out": [], "started": time.monotonic()}
    sel.register(r, selectors.EVENT_READ, key)


def die_with_helper():
    """In a child: kill its process group once the helper is gone, whether
    kine closed it, killed it, or it crashed. The child closes its copy of
    the pipe's write end, so the read end sees EOF when the helper's goes.
    Threads are fine here; only the parent must stay single-threaded."""
    life_r, life_w = LIFE
    os.close(life_w)

    def watch():
        os.read(life_r, 1)
        os.killpg(0, signal.SIGKILL)

    threading.Thread(target=watch, daemon=True).start()


def head(fields, body=b""):
    return json.dumps(fields).encode() + b"\n" + body


# The cookie read's key in `jobs`; lookup ids are numbers.
COOKIES = "cookies"


def read_cookies_again(ydl, sel, jobs):
    """YouTube rotates login cookies during a long run, and a child's
    updates die with it. So after each lookup child ends (answered or
    cancelled), a forked child reads the browser cookies again (Safari:
    ~0.2 s) and hands them back. The parent never waits for it: a lookup
    asked meanwhile forks at once with the cookies it has. A fork, not a
    thread, keeps the parent single-threaded.
    """
    if COOKIES in jobs:
        return  # a read is running; it is as fresh as this one would be

    def work():
        ydl.__dict__.pop("cookiejar", None)
        return head({"ok": True}, pickle.dumps(list(ydl.cookiejar)))

    start(jobs, sel, COOKIES, work, nice=True)


def cookies_read(ydl, job, status):
    """Use the cookies a read handed back, or keep the old ones."""
    secs = time.monotonic() - job["started"]
    try:
        fields, body = parse(b"".join(job["out"]), status)
        if "error" in fields:
            raise RuntimeError(fields["error"])
        cookies = pickle.loads(body)
        jar = type(ydl.cookiejar)()
        for cookie in cookies:
            jar.set_cookie(cookie)
    except Exception as e:  # noqa: BLE001
        send({"warn": f"helper cookie read failed in {secs:.2f}s, keeping the old cookies: {first_line(e)}"})
        return
    ydl.__dict__["cookiejar"] = jar
    send({"log": f"helper cookies read again in {secs:.2f}s, {len(cookies)} cookies"})


def parse(out, status):
    """A finished child's head fields and body. Raises `Died` when the
    child gave no output or did not exit normally."""
    line, _, body = out.partition(b"\n")
    try:
        fields = json.loads(line)
    except ValueError:
        fields = None
    if not isinstance(fields, dict) or not os.WIFEXITED(status) or os.WEXITSTATUS(status):
        raise Died(describe(status))
    return fields, body


class Died(Exception):
    pass


def describe(status):
    if os.WIFSIGNALED(status):
        return f"the child was killed by signal {os.WTERMSIG(status)}"
    if os.WIFEXITED(status) and os.WEXITSTATUS(status):
        return f"the child exited with status {os.WEXITSTATUS(status)}"
    return "the child exited without an answer"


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
    try:
        fields, body = parse(out, status)
    except Died as e:
        send({"id": rid, "died": str(e)})
        return
    for note in fields.get("notes", []):
        send({"log": note})
    if "error" in fields:
        send({"id": rid, "error": fields["error"]})
    else:
        send({"id": rid, "bytes": len(body)}, body)


def look_up(ydl, msg):
    """In a lookup child: one Video's `-J` JSON, or yt-dlp's error."""
    global VIDEO
    VIDEO = msg["video"]
    if msg.get("clients"):
        ydl.params["extractor_args"] = {
            **ydl.params.get("extractor_args", {}),
            "youtube": {"player_client": msg["clients"].split(",")},
        }
    try:
        info = ydl.extract_info(f"https://www.youtube.com/watch?v={VIDEO}", download=False)
        return head({"ok": True, "notes": NOTES}, json.dumps(ydl.sanitize_info(info)).encode())
    except BaseException as e:  # noqa: BLE001
        return head({"error": first_line(e), "notes": NOTES})


if __name__ == "__main__":
    main()
