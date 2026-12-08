"""Unix-only independent TUI oracle. Set HOME to the synthetic fixture first."""
import argparse, errno, fcntl, json, os, pathlib, pty, re, select, signal, struct, sys, termios, time

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary"); ap.add_argument("thread"); ap.add_argument("repo")
    ap.add_argument("--locked", action="store_true"); ap.add_argument("--hold", action="store_true")
    args = ap.parse_args()
    signal.signal(signal.SIGHUP, signal.SIG_IGN)
    repo = pathlib.Path(args.repo).resolve()
    # Never attach this helper to a real profile or an arbitrary working tree.
    home = pathlib.Path(os.environ["HOME"]).resolve()
    assert home.name == "home" and home.parent.name.startswith("cba-qa-") and repo.parent == home.parent
    pid, fd = pty.fork()
    if pid == 0:
        signal.signal(signal.SIGHUP,signal.SIG_DFL)
        os.chdir(repo); os.execve(args.binary, [args.binary,"--resume",args.thread], os.environ.copy())
    fcntl.ioctl(fd,termios.TIOCSWINSZ,struct.pack("HHHH",42,152,0,0))
    os.set_blocking(fd, False)
    trace=lambda s: print(s, file=sys.stderr, flush=True) if os.getenv("CLEW_QA_TRACE") else None
    trace("started TUI: "+str(pid))
    buf=b""; sent=False; status=None; started=time.monotonic(); entered_at=None
    def consume():
        nonlocal buf
        if not select.select([fd],[],[],.04)[0]:return
        try: part=os.read(fd,65536)
        except OSError as exc:
            if exc.errno in (errno.EIO,errno.EAGAIN): return
            raise
        if b"\x1b[6n" in part: os.write(fd,b"\x1b[1;1R")
        buf=(buf+part)[-200000:]
    def clean():
        raw=re.sub(rb"\x1b\][^\x07]*(?:\x07|\x1b\\\\)",b"",buf)
        raw=re.sub(rb"\x1b\[[0-?]*[ -/]*[@-~]",b"",raw)
        return raw.decode(errors="replace")
    records=list((home/".clew"/"threads").glob("*/"+args.thread+".jsonl"))
    assert len(records)==1
    prior=records[0].stat().st_size
    def has_new_answer():
        with records[0].open("rb") as src:
            src.seek(prior)
            return b"QA: second session complete." in src.read()
    try:
        while time.monotonic()-started<20:
            consume(); child,st=os.waitpid(pid,os.WNOHANG)
            if child:status=st;break
            if args.locked:continue
            # The full application must paint before an operator would type.
            if not sent and b"\x1b[?1049h" in buf and time.monotonic()-started>.9:
                if entered_at is None:
                    os.write(fd,b"QA: second workspace task.");entered_at=time.monotonic()
                elif time.monotonic()-entered_at>.45:
                    os.write(fd,b"\r");sent=True
            if sent and has_new_answer():
                trace("confirmed durable answer");break
        if args.locked:
            assert status is not None and os.waitstatus_to_exitcode(status)!=0, "CLI unexpectedly held or survived writer rejection"
            assert re.search(r"thread_active|already.?active|in use|已占用",clean(),re.I), repr(clean()[-700:])
        else:
            assert sent and has_new_answer(), (sent,repr(buf[-600:]))
        if args.hold and not args.locked:
            root=repo.parent
            (root/"cli-holding").touch()
            deadline=time.monotonic()+14
            while not (root/"cli-release").exists() and time.monotonic()<deadline:
                consume()
            assert (root/"cli-release").exists(), "no GUI reverse-conflict receipt"
        print(json.dumps({"realTui":True,"writerRejected":args.locked,"answered":sent},ensure_ascii=False),flush=True)
    finally:
        if status is None:
            trace("TUI cleanup")
            try:os.write(fd,b"\x03")
            except OSError:pass
            # Continue draining terminal restoration frames on macOS; waiting before
            # reading can otherwise hang while the slave waits for its output drain.
            elapsed=time.monotonic()
            while True:
                consume()
                child,_=os.waitpid(pid,os.WNOHANG)
                if child:break
                if time.monotonic()-elapsed>2:
                    os.kill(pid,signal.SIGKILL)
                if time.monotonic()-elapsed>5:raise RuntimeError("TUI did not release")
        os.close(fd)
        trace("closed PTY")
if __name__=="__main__":main()
