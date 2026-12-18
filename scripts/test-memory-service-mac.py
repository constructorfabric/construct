#!/usr/bin/env python3
"""Exercise the macOS supervisor, APFS, worker and PostgreSQL with disposable data.

Run after cargo build -p construct-agent on an unlocked Mac with a recent user
input. The agent enforces its normal 15-minute idle timeout during this test.
The temporary helper links a test credential instead of Credential.swift.
This never accesses a user's Keychain or registers a login agent.
"""

from datetime import datetime, timezone
import json
import mmap
from pathlib import Path
import secrets
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import uuid

PROJECT = Path(__file__).resolve().parents[1]
SPACES = ("work", "personal", "review")

# Compiled only into a disposable directory. No test switch in the shipping helper.
CREDENTIAL = """
import Foundation
struct Credential {
    static func generate() throws -> Self { Self() }
    static func read(id: String, space: String) throws -> Self { Self() }
    func store(id: String, space: String) throws {}
    func password(space: String) throws -> Data {
        if FileManager.default.fileExists(atPath: "deny") { throw VaultError.credentials }
        return Data(("DISPOSABLE-KEY-" + space).utf8)
    }
}
"""


def request(address, line):
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
        client.settimeout(60)
        client.connect(str(address))
        client.sendall((line + "\n").encode())
        with client.makefile("rb") as reader:
            return json.loads(reader.readline())


def wait_for(predicate, description):
    until = time.monotonic() + 45
    while time.monotonic() < until:
        if predicate():
            return
        time.sleep(0.2)
    raise TimeoutError(description)


def check_ciphertext(folder, marker):
    for item in folder.rglob("*"):
        if item.is_symlink() or not item.is_file() or item.stat().st_size == 0:
            continue
        with item.open("rb") as data:
            with mmap.mmap(data.fileno(), 0, access=mmap.ACCESS_READ) as mapped:
                if mapped.find(marker) != -1:
                    raise RuntimeError(f"Found plaintext in {item}")


def write_codex_log(home, marker):
    session = str(uuid.uuid4())
    now = datetime.now(timezone.utc)
    timestamp = now.strftime("%Y-%m-%dT%H:%M:%SZ")
    folder = home / ".codex/sessions" / now.strftime("%Y/%m/%d")
    folder.mkdir(parents=True)
    path = folder / f"rollout-{now:%Y-%m-%dT%H-%M-%S}-{session}.jsonl"
    lines = [
        {"timestamp": timestamp, "type": "session_meta",
         "payload": {"id": session, "cwd": str(home / "project")}},
        {"timestamp": timestamp, "type": "response_item",
         "payload": {"type": "message", "role": "user",
                     "content": [{"type": "input_text", "text": marker.decode()}]}},
    ]
    path.write_text("".join(json.dumps(line) + "\n" for line in lines))
    return path


def exercise(temp, agent):
    home = temp / "home"
    run = temp / "run"
    data = temp / "data"
    for directory in (home, run, data):
        directory.mkdir(mode=0o700)
    env = dict(HOME=str(home), TMPDIR=str(run), XDG_DATA_HOME=str(data),
               PATH="/usr/bin:/bin:/usr/sbin:/sbin", LANG="en_US.UTF-8")
    vaults = data / "construct-vaults"
    control = run / "construct/vault.sock"
    public = run / "construct/agent.sock"
    marker = secrets.token_hex(32).encode()
    legacy = data / "construct"
    config = home / "Library/Application Support/construct"
    legacy.mkdir()
    config.mkdir(parents=True)
    (legacy / "sample").write_bytes(marker)
    settings = json.dumps({"version": 1, "model": {"model": marker.decode()}})
    (config / "settings.json").write_text(settings)
    work = vaults / "work/data/construct"
    personal = vaults / "personal/data/construct"

    def detached():
        return all(not (vaults / space).is_mount() for space in SPACES)

    def migrate():
        before = request(control, "memory-lock-status")
        assert before["state"] == "locked" and before["migration"], before
        (temp / "deny").touch()
        denied = request(control, "memory-migrate")
        assert denied["state"] == "locked" and detached(), denied
        assert (legacy / "sample").read_bytes() == marker
        (temp / "deny").unlink()
        after = request(control, "memory-migrate")
        assert after["state"] == "locked" and not after["migration"], after
        assert not (legacy / "sample").exists() and not (config / "settings.json").exists()
        assert detached()
        for tree in (data, home, run):
            check_ciphertext(tree, marker)
        review = request(control, "memory-review")
        assert review["state"] == "unlocked" and review["space"] == "review", review
        assert not public.exists() and (vaults / "review").is_mount()
        archive = Path(review["archivePath"])
        assert archive.is_relative_to(vaults / "review")
        assert (archive / "data/sample").read_bytes() == marker
        assert (archive / "config/settings.json").read_text() == settings
        lock()
        print("Migration cancellation, encrypted archive and review passed", flush=True)

    def unlock(space):
        opened = request(control, "memory-unlock " + json.dumps({"space": space}))
        assert opened["state"] == "unlocked" and opened["space"] == space, opened
        assert (vaults / space).is_mount()

        def ready():
            status = request(public, "status")
            assert status["status"] == "running"
            for component in ("database", "construct"):
                if status[component]["state"] == "failed":
                    raise RuntimeError(status[component])
                if status[component]["state"] != "ready":
                    return False
            return True

        wait_for(ready, "PostgreSQL and Construct did not become ready")
        print(f"{space} unlocked with PostgreSQL and Construct ready", flush=True)

    def lock():
        status = request(control, "memory-lock")
        assert status["state"] == "locked" and status["space"] is None, status
        assert request(control, "memory-lock-status")["state"] == "locked"
        assert detached() and not public.exists()
        for tree in (data, home, run):
            check_ciphertext(tree, marker)
        print("Locked with no plaintext marker or public socket", flush=True)

    proc = subprocess.Popen([agent, "run"], env=env, cwd=temp)
    try:
        wait_for(control.exists, "No control socket")
        migrate()
        assert not public.exists()
        unlock("work")
        old_socket = public.resolve(strict=True)
        assert not (work / "sample").exists()
        (work / "sample").write_bytes(marker)
        assigned = request(control, 'memory-routes {"codex":"work"}')
        assert assigned["routes"] == {"codex": "work"}, assigned
        consent = {"answered": True, "collection": {
            "enabled": True, "codex": True, "claude_code": False,
            "chatgpt": False, "claude_app": False, "screen": False,
        }}
        saved = request(public, "settings-set " + json.dumps(consent))
        assert "error" not in saved, saved
        assert request(public, "settings-get")["answered"]
        lock()
        log = write_codex_log(home, marker)
        inbox = vaults / "work-inbox"
        wait_for(lambda: any(inbox.glob("*.box")), "Codex was not queued while locked")
        log.unlink()  # Only the encrypted queue can now provide the record.
        assert not public.exists() and detached()
        assert not any((vaults / "personal-inbox").glob("*.box"))
        check_ciphertext(data, marker)
        unlock("personal")
        assert not old_socket.exists()
        assert not (personal / "sample").exists() and not work.exists()
        assert any(inbox.glob("*.box"))
        assert not any((personal / "records/codex").glob("*.jsonl"))
        rejected = request(control, 'memory-routes {"codex":"personal"}')
        assert rejected["routes"] == {"codex": "work"} and rejected.get("error")
        lock()
        unlock("work")
        assert (work / "sample").read_bytes() == marker
        wait_for(lambda: any((work / "records/codex").glob("*.jsonl")),
                 "Queued records were not replayed")
        assert not any(inbox.glob("*.box"))
        assert sum(path.read_bytes().count(marker)
                   for path in (work / "records/codex").glob("*.jsonl")) == 1
        print("Locked Codex queue replayed once in Work only", flush=True)
        proc.kill()
        proc.wait()
        wait_for(detached, "Watcher did not eject after supervisor death")
        check_ciphertext(data, marker)
        print("Verified Work persistence, Personal isolation and crash cleanup")
    finally:
        if proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=45)
        wait_for(detached, "Temporary image still mounted")


def main():
    if sys.platform != "darwin" or not __debug__:
        raise RuntimeError("Run with Python 3 on macOS, with assertions enabled")
    source = PROJECT / "agent/native/Memory.swift"
    binary = Path(sys.argv[1]) if len(sys.argv) == 2 else PROJECT / "target/debug/construct-agent"
    temp = Path(tempfile.mkdtemp(prefix="cv.", dir="/private/tmp"))
    try:
        agent = temp / "construct-agent"
        shutil.copy2(binary, agent)
        stand_in = temp / "StandIn.swift"
        stand_in.write_text(CREDENTIAL)
        helper = temp / "Construct.app/Contents/MacOS/Construct"
        helper.parent.mkdir(parents=True)
        subprocess.run(["xcrun", "swiftc", str(source), str(stand_in),
                        "-o", str(helper)], check=True)
        exercise(temp, agent)
    finally:
        if any((temp / "data/construct-vaults" / name).is_mount() for name in SPACES):
            print(f"Refusing to delete mounted test tree {temp}", file=sys.stderr)
        else:
            shutil.rmtree(temp)


if __name__ == "__main__":
    main()
