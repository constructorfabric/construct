#!/usr/bin/env python3
"""Exercise the macOS supervisor, APFS, worker and PostgreSQL with disposable data.

Run after cargo build -p construct-agent on an unlocked Mac with a recent user
input. The agent enforces its normal 10-minute idle timeout during this test.
The temporary helper links a test credential instead of Credential.swift.
This never accesses a user's Keychain or registers a login agent.
"""

from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import mmap
import os
import signal
from pathlib import Path
import secrets
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import uuid

PROJECT = Path(__file__).resolve().parents[1]
OLD_VOLUMES = ("work", "personal", "review")

# Compiled only into a disposable directory. No test switch in the shipping helper.
CREDENTIAL = """
import CryptoKit
import Foundation
struct Authorization {
    init(_ reason: String) {}
}
enum Keychain {
    static func file(_ id: String) -> URL {
        let name = id.replacingOccurrences(of: "/", with: "_")
        return URL(fileURLWithPath: "test-policy-" + name)
    }
    static func read(id: String) throws -> Data? {
        if FileManager.default.fileExists(atPath: "policy-blocked") {
            throw VaultError.policyUnavailable
        }
        let file = file(id)
        guard FileManager.default.fileExists(atPath: file.path) else { return nil }
        return try Data(contentsOf: file)
    }
    static func write(_ data: Data, id: String, replace: Bool) throws {
        let file = file(id)
        guard FileManager.default.fileExists(atPath: file.path) == replace
        else { throw VaultError.credentials }
        try data.write(to: file, options: .atomic)
    }
}
struct Credential: Codable {
    static func confirm(_ authorization: Authorization) throws {
        if FileManager.default.fileExists(atPath: "deny") { throw VaultError.credentials }
    }
    static func wrappingCredential() throws -> Self { Self() }
    func wrappingKey(account: String) throws -> SymmetricKey {
        SymmetricKey(data: SHA256.hash(data: Data(account.utf8)))
    }
    static func create(automatic: Bool) throws -> (Self, Data) {
        if !automatic { try confirm(Authorization("open")) }
        return (Self(), Data("DISPOSABLE-KEY-memory".utf8))
    }
    func password(authorization: Authorization? = nil) throws -> Data {
        try Self.confirm(authorization ?? Authorization("open"))
        return Data("DISPOSABLE-KEY-memory".utf8)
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


def change_privacy(control, enabled, minutes=10):
    body = json.dumps({"enabled": enabled, "minutes": minutes})
    return request(control, "memory-privacy " + body)


def policy(helper, cwd, root, action="status", refused=False):
    result = subprocess.run([helper, root, "policy", action], cwd=cwd,
                            stdout=subprocess.PIPE, text=True, stdin=subprocess.DEVNULL)
    assert result.returncode == (77 if refused else 0), result
    return result.stdout.strip()


def first_choice(temp, agent, helper):
    # An empty installation can enable automatic opening without a fingerprint.
    for name in ("home", "run", "data"):
        (temp / name).mkdir(parents=True)
    env = dict(HOME=str(temp / "home"), TMPDIR=str(temp / "run"), XDG_DATA_HOME=str(temp / "data"),
               PATH="/usr/bin:/bin:/usr/sbin:/sbin", LANG="en_US.UTF-8")
    control = temp / "run/construct/vault.sock"
    (temp / "deny").touch()
    proc = subprocess.Popen([agent, "run"], env=env, cwd=temp)
    try:
        wait_for(control.exists, "No first-run socket")
        initial = request(control, "memory-lock-status")
        assert initial["state"] == "locked" and initial["existing"] is False, initial
        assert initial["privacy"] == {"enabled": True, "asked": False, "minutes": 10}, initial
        denied = change_privacy(control, True)
        assert denied.get("error") and not denied["privacy"]["asked"], denied
        off = change_privacy(control, False)
        assert off["privacy"] == {"enabled": False, "asked": True, "minutes": 10}, off
        assert request(control, "memory-lock-status")["privacy"] == off["privacy"]
        print("First-run authorization cancellation and automatic opening passed", flush=True)
    finally:
        proc.terminate()
        proc.wait(timeout=45)
    root = temp / "data/construct-vaults/profile"
    identity = root / "profile-id"
    first = uuid.UUID(identity.read_text())
    assert first.version == 4 and identity.stat().st_mode & 0o777 == 0o600
    assert policy(helper, temp, root) == "disabled"
    # Simulate a reinstall without removing the login Keychain.
    root.rename(temp / "previous")
    root.mkdir(mode=0o700)
    assert policy(helper, temp, root) == "unset"
    assert not identity.exists()
    assert policy(helper, temp, root, "disable") == "disabled"
    assert uuid.UUID(identity.read_text()) != first
    assert len(list(temp.glob("test-policy-*"))) == 2
    identity.chmod(0o644)
    policy(helper, temp, root, refused=True)
    identity.chmod(0o600)
    identity.write_text("invalid")
    policy(helper, temp, root, "disable", refused=True)
    identity.unlink()
    identity.symlink_to(temp / "previous/profile-id")
    policy(helper, temp, root, refused=True)
    print("Fresh profiles ignore previous choices and reject unsafe IDs", flush=True)


def legacy_policy(temp, helper):
    # Reuse the detached disposable disk as a markerless v2 installation.
    root = temp / "legacy"
    root.mkdir(mode=0o700)
    vaults = temp / "data/construct-vaults/profile"
    key, = vaults.glob("memory-*.key")
    key.rename(root / key.name)
    (vaults / "memory.sparsebundle").rename(root / "memory.sparsebundle")
    assert policy(helper, temp, root, "disable") == "disabled"
    assert policy(helper, temp, root) == "disabled"
    assert not (root / "profile-id").exists()
    root.rename(temp / "legacy-backup")
    root.mkdir(mode=0o700)
    assert policy(helper, temp, root) == "unset"
    assert policy(helper, temp, root, "enable") == "enabled"
    root.rename(temp / "new")
    (temp / "legacy-backup").rename(root)
    assert policy(helper, temp, root) == "disabled"
    print("Legacy profile keeps its choice without affecting reinstalls", flush=True)


def check_worker_log(public, agent_log, marker):
    """Use a local model so the real worker has a known token count and private text."""
    secret = marker.decode()

    class Model(BaseHTTPRequestHandler):
        def do_POST(self):
            body = self.rfile.read(int(self.headers["Content-Length"]))
            if b"reject-test-key" in body:
                self.send_response(401)
                self.end_headers()
                return
            matches = marker in body
            content = json.dumps({"matches": [{"kind": "project", "name": secret, "id": "1"}]})
            reply = json.dumps({
                "choices": [{"message": {"role": "assistant", "content": content}}],
                "usage": {"prompt_tokens": 1234 if matches else 1, "completion_tokens": 56},
            }).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(reply)))
            self.end_headers()
            self.wfile.write(reply)

    with HTTPServer(("127.0.0.1", 0), Model) as server:
        settings = {"model": {"base_url": f"http://127.0.0.1:{server.server_port}/v1",
                              "model": "local", "api_key": secret}}
        saved = request(public, "settings-set " + json.dumps(settings))
        assert "error" not in saved, "Could not configure disposable model"
        query = {"kinds": [{"kind": "project", "names": [secret],
                            "candidates": [{"id": "1", "name": "Test project"}]}]}
        # Background calls may also arrive while the model is configured.
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            assert request(public, "memory-match " + json.dumps(query))["state"] == "working"
            wait_for(lambda: b"model: tokens in=1234 out=56" in agent_log.read_bytes().splitlines(),
                     "Worker usage missing from the agent log")
            wait_for(lambda: request(public, "memory-match " + json.dumps(query))["state"] == "done",
                     "The worker did not cache the model response")
            rejected = json.dumps(query).replace(secret, "reject-test-key")
            assert request(public, "memory-match " + rejected)["state"] == "working"
            wait_for(lambda: request(public, "status")["model_state"] == "key_rejected",
                     "The worker did not register the rejected key")
        finally:
            server.shutdown()
            thread.join()
    assert marker not in agent_log.read_bytes(), "Private content reached the agent log"
    print("Model usage reached the supervisor log without private content", flush=True)
    return query


def install_test_claude(home):
    """Only the explicit memory match costs anything, regardless of other background calls."""
    folder = home / "bin"
    folder.mkdir()
    program = folder / "claude"
    program.write_text("""#!/bin/sh
case "$1" in
    --version) echo '2.0.0 (Claude Code)' ;;
    auth) echo '{"loggedIn":true}' ;;
    *)
        cost=0
        if grep -q 'spend-check-fixture'; then cost=0.25; fi
        printf '{"type":"result","subtype":"success","result":"{}","total_cost_usd":%s}' "$cost"
        ;;
esac
""")
    program.chmod(0o700)
    return folder


def reach_spend_cap(public):
    settings = {"chat": {"harness": "claude-code", "spend_cap_usd_per_hour": 0.25}}
    assert "error" not in request(public, "settings-set " + json.dumps(settings))
    query = {"kinds": [{"kind": "project", "names": ["spend-check-fixture"],
                        "candidates": [{"id": "1", "name": "Test project"}]}]}
    assert request(public, "memory-match " + json.dumps(query))["state"] == "working"
    wait_for(lambda: request(public, "status")["spend_cap"]["state"] == "reached",
             "The test call did not reach the spending cap")
    cap = request(public, "status")["spend_cap"]
    assert cap["spent_usd"] == 0.25 and cap["frees_at"], cap
    return cap


def exercise(temp, agent):
    home = temp / "home"
    run = temp / "run"
    data = temp / "data"
    for directory in (home, run, data):
        directory.mkdir(mode=0o700)
    env = dict(HOME=str(home), TMPDIR=str(run), XDG_DATA_HOME=str(data),
               PATH="/usr/bin:/bin:/usr/sbin:/sbin", LANG="en_US.UTF-8")
    env["PATH"] = str(install_test_claude(home)) + ":" + env["PATH"]
    previous = data / "construct-vaults"
    vaults = previous / "profile"
    control = run / "construct/vault.sock"
    public = run / "construct/agent.sock"
    marker = secrets.token_hex(32).encode()
    mount = vaults / "memory"
    profile = mount / "data/construct"
    previous.mkdir(mode=0o700)
    # Simulate previous installations. The single-profile agent must leave
    # these paths alone and create an independent memory.sparsebundle.
    old = [data / "construct", home / "Library/Application Support/construct"]
    old += [previous / f"{name}.sparsebundle" for name in (*OLD_VOLUMES, "memory")]
    for path in old:
        path.mkdir(parents=True)
        (path / "old-sample").write_bytes(b"do not import")

    def detached():
        return not mount.is_mount()

    def unlock():
        opened = request(control, "memory-unlock")
        assert opened["state"] == "unlocked", opened
        assert set(opened) <= {"state", "privacy", "existing", "error"}, opened
        assert mount.is_mount() and (vaults / "memory.sparsebundle").is_dir()
        assert not (profile / "old-sample").exists()
        assert all((path / "old-sample").read_bytes() == b"do not import" for path in old)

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
        print("Memory opened with PostgreSQL and Construct ready", flush=True)

    def lock():
        status = request(control, "memory-lock")
        assert status["state"] == "locked", status
        assert request(control, "memory-lock-status")["state"] == "locked"
        assert detached() and not public.exists()
        for tree in (data, home, run):
            check_ciphertext(tree, marker)
        print("Locked with no plaintext marker or public socket", flush=True)

    proc = subprocess.Popen([agent, "run"], env=env, cwd=temp)
    try:
        wait_for(control.exists, "No control socket")
        initial = request(control, "memory-lock-status")
        assert initial["state"] == "locked" and not initial.get("existing"), initial
        assert initial["privacy"]["asked"] and initial["privacy"]["enabled"], initial
        assert not public.exists()
        (temp / "deny").touch()
        denied = request(control, "memory-unlock")
        assert denied["state"] == "locked" and denied.get("error") and detached(), denied
        assert not (vaults / "memory.sparsebundle").exists()
        (temp / "deny").unlink()
        unlock()
        assert not request(public, "settings-get")["answered"]
        (profile / "sample").write_bytes(marker)
        lock()
        assert not any(temp.glob("test-policy-*")), "Protected setup wrote to the Keychain"
        key, = vaults.glob("memory-*.key")
        assert key.stat().st_mode & 0o777 == 0o600
        assert b"DISPOSABLE-KEY" not in key.read_bytes()
        # An unavailable login Keychain must still permit a protected open.
        proc.terminate()
        proc.wait(timeout=45)
        (temp / "policy-blocked").touch()
        (temp / "deny").touch()
        agent_log = temp / "agent.log"
        with agent_log.open("wb") as stderr:
            proc = subprocess.Popen([agent, "run"], env=env, cwd=temp, stderr=stderr)
        wait_for(control.exists, "No control socket after upgrade")
        existing = request(control, "memory-lock-status")
        assert existing["privacy"]["enabled"] and existing["privacy"]["asked"], existing
        denied = request(control, "memory-unlock")
        assert denied.get("error") and denied["state"] == "locked" and detached(), denied
        assert not any(temp.glob("test-policy-*"))
        (temp / "deny").unlink()
        assert not public.exists()
        unlock()
        (temp / "policy-blocked").unlink()
        assert not any(temp.glob("test-policy-*"))
        print("Protected unlock works with a blocked login Keychain", flush=True)
        old_socket = public.resolve(strict=True)
        (temp / "deny").touch()
        denied = change_privacy(control, False)
        assert denied.get("error") and denied["privacy"]["enabled"], denied
        (temp / "deny").unlink()
        disabled = change_privacy(control, False)
        assert disabled["privacy"] == {"enabled": False, "asked": True, "minutes": 10}, disabled
        (temp / "deny").touch()
        assert (profile / "sample").read_bytes() == marker
        consent = {"answered": True, "collection": {
            "enabled": True, "codex": True, "claude_code": False,
            "chatgpt": False, "claude_app": False, "screen": False,
        }}
        saved = request(public, "settings-set " + json.dumps(consent))
        assert "error" not in saved, saved
        assert request(public, "settings-get")["answered"]
        lock()
        log = write_codex_log(home, marker)
        inbox = vaults / "memory-inbox"
        wait_for(lambda: any(inbox.glob("*.box")), "Codex was not queued while locked")
        log.unlink()  # Only the encrypted queue can now provide the record.
        assert not public.exists() and detached()
        check_ciphertext(data, marker)
        # The saved policy is automatic, but the Keychain goes away. A denied
        # prompt must refresh the displayed policy and never mount the disk.
        (temp / "policy-blocked").touch()
        refused = request(control, "memory-unlock")
        assert refused["state"] == "locked" and refused.get("error") and detached(), refused
        assert refused["privacy"]["enabled"], refused
        # Even if the Keychain recovers, this unlock was requested with
        # authentication enabled. Honor it and refresh the next attempt.
        (temp / "policy-blocked").unlink()
        refused = request(control, "memory-unlock")
        assert refused["state"] == "locked" and refused.get("error") and detached(), refused
        assert not refused["privacy"]["enabled"], refused
        print("Opening honors both current and previously displayed protection", flush=True)
        # Automatic access must work with all authorization requests refused.
        unlock()
        assert not old_socket.exists()
        refused = change_privacy(control, True, 30)
        assert refused.get("error") and not refused["privacy"]["enabled"], refused
        (temp / "deny").unlink()
        enabled = change_privacy(control, True, 30)
        assert enabled["privacy"] == {"enabled": True, "asked": True, "minutes": 30}, enabled
        stored, = temp.glob("test-policy-*")
        assert stored.read_bytes() == b"enabled"
        assert request(control, "memory-lock-status")["privacy"] == enabled["privacy"]
        print("Privacy changes, denied changes and cleanup of automatic access passed", flush=True)
        lock()
        (temp / "deny").touch()
        denied = request(control, "memory-unlock")
        assert denied["state"] == "locked" and denied.get("error") and detached(), denied
        (temp / "deny").unlink()
        key.chmod(0o644)
        rejected = request(control, "memory-unlock")
        assert rejected["state"] == "locked" and rejected.get("error") and detached(), rejected
        key.chmod(0o600)
        unlock()
        assert (profile / "sample").read_bytes() == marker
        wait_for(lambda: any((profile / "records/codex").glob("*.jsonl")),
                 "Queued records were not replayed")
        assert not any(inbox.glob("*.box"))
        assert sum(path.read_bytes().count(marker)
                   for path in (profile / "records/codex").glob("*.jsonl")) == 1
        print("Locked Codex queue replayed once", flush=True)
        query = check_worker_log(public, agent_log, marker)
        lock()
        unlock()
        # The model server has stopped. A repeat must return the saved answer immediately.
        assert request(public, "status")["model_state"] == "key_rejected"
        answer = request(public, "memory-match " + json.dumps(query))
        assert answer["state"] == "done" and answer["matches"][0]["id"] == "1"
        print("Cached matches and rejected-key status survived locking", flush=True)
        cap = reach_spend_cap(public)
        lock()
        unlock()
        assert request(public, "status")["spend_cap"] == cap
        # A dead worker cannot stop PostgreSQL. Verify the supervisor can still
        # eject the disk, then start a clean worker on the next unlock.
        worker_pid = request(public, "status")["pid"]
        parent = subprocess.check_output(
            ["/bin/ps", "-p", str(worker_pid), "-o", "ppid="], text=True)
        assert int(parent) == proc.pid
        os.kill(worker_pid, signal.SIGKILL)
        wait_for(lambda: request(control, "memory-lock-status")["state"] == "locked",
                 "Worker death did not lock the profile")
        assert detached() and not public.exists()
        unlock()
        assert (profile / "sample").read_bytes() == marker
        print("Worker crash stopped PostgreSQL and allowed a clean reopen", flush=True)
        assert request(public, "status")["spend_cap"] == cap
        assert agent_log.read_bytes().count(b"model: the hourly spend cap is reached") == 1
        print("Spending cap and original expiry survived locking and worker death", flush=True)
        proc.kill()
        proc.wait()
        wait_for(detached, "Watcher did not eject after supervisor death")
        assert marker not in agent_log.read_bytes(), "Private content reached the agent log"
        check_ciphertext(data, marker)
        print("Verified memory persistence, old volume isolation and crash cleanup")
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
        for name in OLD_VOLUMES:
            for operation in ("open", "close"):
                result = subprocess.run([helper, temp, name, operation], cwd=temp, stdin=subprocess.DEVNULL)
                assert result.returncode == 64, "The helper accepted a removed volume command"
        first_choice(temp / "fresh", agent, helper)
        exercise(temp, agent)
        legacy_policy(temp, helper)
    finally:
        if any((temp / "data/construct-vaults/profile" / name).is_mount() for name in ("memory", *OLD_VOLUMES)):
            print(f"Refusing to delete mounted test tree {temp}", file=sys.stderr)
        else:
            shutil.rmtree(temp)


if __name__ == "__main__":
    main()
