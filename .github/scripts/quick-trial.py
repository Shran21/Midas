"""Support without installation, tried from the download to the end with the real programs.

    quick-trial.py

Starts a server with a throwaway database, downloads the program from it, reads the code from its
window, takes it in as an operator, asks for remote support, presses the user's Allow and closes
the program. Local tool for Windows: it contacts only 127.0.0.1, installs nothing and leaves
nothing running. Windows of the program show on the desktop for a few seconds.
"""

import csv
import ctypes
import hashlib
import hmac
import http.client
import json
import os
import pathlib
import secrets
import shutil
import socket
import ssl
import subprocess
import sys
import time

if os.name != "nt":
    raise SystemExit("the program for quick support runs on Windows only")
root = pathlib.Path(__file__).resolve().parents[2]
work = root / ".local/quick-trial"
release = root / "target/release"
binaries = pathlib.Path(os.environ.get("MIDAS_TEST_POSTGRES_BIN", root / ".local/tools/postgres-18.6/pgsql/bin")).resolve()
flags = subprocess.CREATE_NO_WINDOW
origin = "https://localhost:5173"
user32 = ctypes.windll.user32
WM_CLOSE, TDM_CLICK_BUTTON, ALLOW = 0x0010, 0x0400 + 102, 100
READ = r"""
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$own = New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::ProcessIdProperty, %d)
$tree = [Windows.Automation.TreeScope]
[Windows.Automation.AutomationElement]::RootElement.FindAll($tree::Children, $own) | ForEach-Object {
  $_.FindAll($tree::Descendants, [Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name } }
"""


def free_port():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


def wait(what, seconds=30):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        if found := what():
            return found
        time.sleep(0.3)
    raise SystemExit(f"waited in vain: {what.__name__}")


def windows(process):
    found = []

    @ctypes.WINFUNCTYPE(ctypes.c_bool, ctypes.c_void_p, ctypes.c_void_p)
    def visit(window, _):
        owner = ctypes.c_ulong()
        user32.GetWindowThreadProcessId(ctypes.c_void_p(window), ctypes.byref(owner))
        if owner.value == process and user32.IsWindowVisible(ctypes.c_void_p(window)):
            kind, title = ctypes.create_unicode_buffer(64), ctypes.create_unicode_buffer(128)
            user32.GetClassNameW(ctypes.c_void_p(window), kind, 64)
            user32.GetWindowTextW(ctypes.c_void_p(window), title, 128)
            found.append((window, kind.value, title.value))
        return True

    user32.EnumWindows(visit, None)
    return found


shutil.rmtree(work, ignore_errors=True)
work.mkdir(parents=True)
identity = subprocess.check_output(["whoami", "/user", "/fo", "csv", "/nh"], text=True, creationflags=flags)
sid = next(csv.reader(identity.strip().splitlines()))[1]
subprocess.run(["icacls", str(work), "/grant:r", f"*{sid}:(OI)(CI)F"], check=True, stdout=subprocess.DEVNULL)
words = {name: secrets.token_urlsafe(24) for name in ("admin", "migrator", "runtime")}
port, web, agents = free_port(), free_port(), free_port()
admin = ["-h", "127.0.0.1", "-p", port, "-U", "midas_trial_admin", "-v", "ON_ERROR_STOP=1", "-d", "midas"]


def pg(name, *arguments, capture=False):
    done = subprocess.run([str(binaries / f"{name}.exe"), *map(str, arguments)], creationflags=flags, text=True,
                          env={**os.environ, "PGPASSWORD": words["admin"], "PGCLIENTENCODING": "UTF8"},
                          capture_output=capture, stdout=None if capture else subprocess.DEVNULL, encoding="utf-8")
    if done.returncode:
        raise SystemExit(f"{name} failed: {(done.stderr or '').strip()}")
    return done.stdout


def sql(query):
    (work / "query.sql").write_text(query, encoding="utf-8")
    return pg("psql", *admin, "-qAt", "-f", work / "query.sql", capture=True).strip()


(work / "password").write_text(words["admin"], encoding="utf-8")
pg("initdb", "-D", work / "data", "-U", "midas_trial_admin", "--pwfile", work / "password",
   "--auth-host=scram-sha-256", "--auth-local=scram-sha-256", "--encoding=UTF8", "--locale=C", "--no-instructions")
(work / "password").unlink()
pg("pg_ctl", "-D", work / "data", "-l", work / "postgres.log", "-o", f"-h 127.0.0.1 -p {port}", "-w", "start")
server = program = None
try:
    pg("createdb", *admin[:-4], "midas")
    pg("psql", *admin, "-f", root / "server/database/bootstrap.sql")
    sql(f"CREATE ROLE midas_trial_migrator LOGIN PASSWORD '{words['migrator']}'; GRANT midas_owner TO midas_trial_migrator;"
        f"CREATE ROLE midas_trial_runtime LOGIN PASSWORD '{words['runtime']}'; GRANT midas_runtime TO midas_trial_runtime;")
    base = f"127.0.0.1:{port}/midas"
    local = {**os.environ, "MIDAS_DATABASE_LOCAL_PLAINTEXT": "1", "MIDAS_AUTH_ORIGIN": origin, "MIDAS_DEV_DIR": str(work),
             "MIDAS_DATABASE_URL": f"postgresql://midas_trial_runtime:{words['runtime']}@{base}"}
    subprocess.run([release / "midas-db.exe"], check=True, env={
        **local, "MIDAS_MIGRATION_DATABASE_URL": f"postgresql://midas_trial_migrator:{words['migrator']}@{base}"})
    subprocess.run([release / "examples/dev_seed.exe"], check=True, stdout=subprocess.DEVNULL, env=local)
    subprocess.run([release / "examples/dev_fleet.exe", "ca"], check=True, stdout=subprocess.DEVNULL, env=local)
    (work / "credentials.txt").unlink(missing_ok=True)
    server = subprocess.Popen(
        [release / "midas-server.exe", "--bind", f"127.0.0.1:{web}", "--tls-cert", work / "tls.pem", "--tls-key",
         work / "tls.key", "--agent-bind", f"127.0.0.1:{agents}", "--agent-ca", work / "agent-ca.pem",
         "--agent-ca-key", work / "agent-ca-key.pem"], creationflags=flags, stderr=subprocess.STDOUT,
        env={**local, "MIDAS_AUTH_KEY_FILE": str(work / "auth.key"), "RUST_LOG": "info",
             "MIDAS_QUICK_AGENTS": f"127.0.0.1:{agents}", "MIDAS_QUICK_PROGRAM": str(release / "midas-quick.exe")},
        stdout=open(work / "server.log", "ab"))
    trust = ssl.create_default_context(cafile=work / "tls.pem")

    def call(method, path, body=None, headers=None):
        connection = http.client.HTTPSConnection("127.0.0.1", web, context=trust, timeout=20)
        connection.request(method, path, None if body is None else json.dumps(body),
                           {"content-type": "application/json", **(headers or {})})
        answer = connection.getresponse()
        return answer.status, answer.headers, answer.read()

    def listening():
        try:
            return call("GET", "/quick/windows")
        except OSError:
            return None

    status, headers, content = wait(listening)
    name = headers["content-disposition"].split('"')[1]
    print("download", status, name, len(content))
    assert status == 200 and name == "midas-support_localhost_5173.exe", (status, name)
    # Named after the panel's address, which is not where this trial's server listens.
    file = work / f"midas-support_127.0.0.1_{web}.exe"
    file.write_bytes(content)

    # The server keeps only a digest of a session, so this trial can write itself one.
    token = secrets.token_bytes(32)
    operator = sql("SELECT id FROM midas.operators WHERE login = 'admin'")
    tenant = sql("SELECT id FROM midas.tenants ORDER BY name LIMIT 1")
    digest = hashlib.sha256(b"browser-session\0" + token).hexdigest()
    sql("INSERT INTO midas.browser_sessions (id, token_hash, operator_id, credential_version, authentication_method, "
        f"authenticated_at, expires_at, idle_expires_at, idle_seconds) SELECT gen_random_uuid(), '\\x{digest}', id, "
        "credential_version, 'passkey', clock_timestamp(), clock_timestamp() + interval '1 hour', clock_timestamp() + "
        f"interval '1 hour', 3600 FROM midas.operators WHERE id = '{operator}'")
    signed = {"cookie": f"__Host-midas-session={token.hex()}", "origin": origin,
              "x-csrf-token": hmac.new(token, b"midas/browser-session/csrf/v1", hashlib.sha256).hexdigest()}

    def api(method, path, body=None):
        status, _, content = call(method, f"/api/tenants/{tenant}{path}", body, signed)
        return status, json.loads(content or b"null")

    program = subprocess.Popen([file, "--ca", work / "tls.pem"])

    def texts():
        done = subprocess.run(["powershell", "-NoProfile", "-Command", READ % program.pid], capture_output=True,
                              text=True, encoding="utf-8", errors="replace", creationflags=flags)
        return done.stdout.splitlines()

    def code():
        return next((one for one in texts() if len(one) == 11 and one.replace(" ", "").isdigit()), None)

    shown = wait(code)
    print("a code is shown")
    assert api("POST", "/quick", {"code": "000000000"})[0] == 404
    status, taken = api("POST", "/quick", {"code": shown})
    assert status in (200, 201), (status, taken)
    device = taken["device"]
    assert api("POST", "/quick", {"code": shown})[0] == 404, "a code works once"

    def session():
        status, view = api("POST", f"/devices/{device}/remote-sessions")
        return status == 200 and view["sessions"] and view["sessions"][0]

    chosen = wait(session)
    print("online with its own session:", chosen["presence"], chosen["console"])
    ask = {"mode": "normal", "uac": False, "session": chosen["selection"]}
    refused, view = api("POST", f"/devices/{device}/remote-requests", {**ask, "mode": "administrative"})

    def request():
        return api("GET", f"/devices/{device}/remote-requests/{view['id']}")[1]

    if refused == 202:
        def answered():
            state = request()
            return state["state"] != "waiting" and state
        assert wait(answered)["state"] == "unavailable", "there is no administrative mode"
    status, view = api("POST", f"/devices/{device}/remote-requests", ask)
    assert status == 202, (status, view)
    main = [one[0] for one in windows(program.pid)]

    def question():
        return next((one for one in windows(program.pid) if one[1] == "#32770" and "MIDAS" in one[2]
                     and "gyors" not in one[2] and "quick" not in one[2]), None)

    asked = wait(question)
    print("the user is asked:", asked[2])
    time.sleep(3)
    user32.PostMessageW(ctypes.c_void_p(asked[0]), TDM_CLICK_BUTTON, ALLOW, 0)

    def active():
        return request()["state"] == "active"

    wait(active)

    def indicator():
        return next((one for one in windows(program.pid) if one[1] == "MidasRemoteIndicator"), None)

    wait(indicator)
    print("the session runs, and its window shows")
    own = next(one for one in windows(program.pid) if "gyors" in one[2] or "quick" in one[2])
    user32.PostMessageW(ctypes.c_void_p(own[0]), WM_CLOSE, 0, 0)
    assert program.wait(timeout=20) == 0

    def over():
        return sql(f"SELECT enrollment FROM midas.devices WHERE id = '{device}'") == "revoked"

    wait(over, 10)
    log = sql(f"SELECT string_agg(action, ' ' ORDER BY sequence) FROM midas.tenant_audit WHERE tenant_id = '{tenant}'")
    print("closed and revoked; log:", log)
    assert "quick.claim" in log and "quick.end" in log
finally:
    for process in (program, server):
        if process and process.poll() is None:
            process.kill()
            process.wait()
    pg("pg_ctl", "-D", work / "data", "-m", "fast", "-w", "stop")
log = (work / "server.log").read_text(encoding="utf-8", errors="replace")
shutil.rmtree(work, ignore_errors=True)
assert shown.replace(" ", "") not in log and shown not in log, "the code is in the server's log"
print("support without installation works from the download to the end")
