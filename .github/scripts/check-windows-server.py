"""Installs and upgrades the whole server on this Windows machine. Only for throwaway CI machines.

    check-windows-server.py build <folder>    the setup of this version and of two later ones
    check-windows-server.py trial <folder>    installs, upgrades and removes them, then sets up
                                              the emptied machine again from an encrypted backup

The first setup carries the previous PostgreSQL and eturnal, so that all parts are upgraded.
"""

import hashlib
import json
import os
import pathlib
import re
import secrets
import shutil
import ssl
import subprocess
import sys
import tempfile
import time
import urllib.request

import trial_certificates
import trial_customer
import trial_releases
import trial_versions

NAMES = ["midas.example.test", "agents.example.test", "relay.example.test"]
DATA = pathlib.Path(os.environ["ProgramData"], "MIDAS")
PROGRAMS = pathlib.Path(os.environ["ProgramFiles"], "MIDAS")
SETUP = PROGRAMS / "Server/midas-setup.exe"
OPENSSL = pathlib.Path(os.environ["ProgramFiles"], "Git/usr/bin/openssl.exe")
OUTSIDE = pathlib.Path(r"C:\midas-audit")
BACKUPS = pathlib.Path(r"C:\midas-backup")
work = pathlib.Path(tempfile.mkdtemp(prefix="midas-trial-"))
# PowerShell 7 hands down a module path that Windows PowerShell cannot load its own modules from.
os.environ.pop("PSModulePath", None)
folder = pathlib.Path(sys.argv[2]).resolve()


def run(*command, check=True, text=None, **options):
    result = subprocess.run([str(part) for part in command], capture_output=True, input=text,
                            encoding="utf-8", errors="replace", timeout=900, **options)
    if check and result.returncode:
        raise RuntimeError(f"{command[:4]} gave {result.returncode}:\n{result.stdout[-6000:]}\n{result.stderr[-6000:]}")
    return result


def powershell(script):
    text = run("powershell", "-NoProfile", "-Command", f"{script} | ConvertTo-Json -Compress -Depth 3").stdout
    found = json.loads(text) if text.strip() else []
    return found if isinstance(found, list) else [found]


def build():
    target = pathlib.Path("target").resolve()
    signing = target / "signing.json"
    folder.mkdir(parents=True, exist_ok=True)
    publisher, stranger = (trial_releases.Publisher(work / name, OPENSSL) for name in ("publisher", "stranger"))
    os.environ["MIDAS_RELEASE_KEYS"] = publisher.public
    os.environ["MIDAS_RELEASE_SIGNER"] = trial_releases.SIGNER
    subprocess.run(["cargo", "build", "--locked", "-p", "midas-release"], check=True)
    tool = target / "debug/midas-release.exe"
    for version, components in [("0.1.0", "previous"), *((later, "current") for later in trial_versions.LATER)]:
        source = pathlib.Path.cwd() if version == "0.1.0" else trial_versions.make(version, work / version)
        subprocess.run(["cargo", "build", "--release", "--locked", "-p", "midas-server", "-p", "midas-agent-windows", "--bins",
                        "--target-dir", str(target)], cwd=source, check=True)
        if version == "0.1.0":
            subprocess.run([sys.executable, ".github/scripts/check-signing.py", str(signing),
                            str(target / "release/midas-setup.exe")], check=True)
        subprocess.run([sys.executable, ".github/scripts/build-windows-setup.py", "--programs", str(target / "release"),
                        "--source", str(source), "--output", str(folder / f"setup-{version}.exe"),
                        "--components", components, "--signing", str(signing)], check=True)
        agent = folder / f"agent-{version}.msi"
        subprocess.run([sys.executable, ".github/scripts/build-agent-msi.py", "--programs", str(target / "release"),
                        "--source", str(source), "--output", str(agent), "--signing", str(signing)], check=True)
        publisher.release(tool, version, [agent], folder / f"{version}.release")
    stranger.release(tool, "0.2.0", [agent], folder / "foreign.release")
    shutil.copy(signing.with_suffix(".cer"), folder)


def say(text):
    print(f"{time.monotonic() - started:.0f} s: {text}", flush=True)


def setup(version, *options, check=True):
    log = work / f"setup-{version}{'-remove' if options else ''}.log"
    result = run(folder / f"setup-{version}.exe", "/quiet", "/norestart", *options, "/log", log, check=False)
    if check and result.returncode not in (0, 3010):
        for part in sorted(work.glob(f"{log.stem}*.log")):
            print(f"--- {part.name}\n{read(part)[-12000:]}", flush=True)
        raise RuntimeError(f"setup {version} gave {result.returncode}")
    return result.returncode


def read(file):
    data = file.read_bytes()
    return data.decode("utf-16" if data[:2] in (b"\xff\xfe", b"\xfe\xff") else "utf-8", errors="replace")


def refused(command, reason):
    result = run(*command, check=False)
    output = result.stdout + result.stderr
    if result.returncode == 0 or not re.search(reason, output, re.I):
        raise RuntimeError(f"{command} was not refused for {reason!r}:\n{output[-4000:]}")


def sql(statement):
    password = (DATA / "server/secrets/postgres.password").read_text()
    return run(PROGRAMS / "PostgreSQL/bin/psql.exe", "-h", "127.0.0.1", "-U", "postgres", "-d", "midas",
               "-X", "-A", "-t", "-v", "ON_ERROR_STOP=1", "-f", "-", text=statement,
               env=dict(os.environ, PGPASSWORD=password)).stdout.strip()


def services():
    listing = powershell("Get-CimInstance Win32_Service | Where-Object { $_.Name -like 'Midas*' -or "
                         "$_.DisplayName -like 'eturnal*' } | Select-Object Name, DisplayName, State, StartMode, StartName")
    return {("relay" if entry["DisplayName"].startswith("eturnal") else entry["Name"]): entry for entry in listing}


def evidence(clean=True):
    """Waits for a checkpoint in the outside folder and holds the log against it."""
    for _ in range(90):
        if any(OUTSIDE.iterdir()):
            break
        time.sleep(1)
    assert "ok      audit checkpoints (folder)" in run(SETUP, "check", check=False).stdout
    key = run(SETUP, "audit", "key").stdout.strip()
    result = run(SETUP, "audit", "verify", "--checkpoints", OUTSIDE, "--key", key, check=False)
    assert (result.returncode == 0) == clean, result.stdout + result.stderr
    return result.stdout


def healthy(version, postgres, relay):
    assert run(SETUP, "--version").stdout.strip().endswith(version), run(SETUP, "--version").stdout
    report = run(SETUP, "check").stdout
    for part in ["database", "web panel", "agents' listener", "relay", "backup", "notes of revocations"]:
        assert re.search(rf"^ok +{part}\r?$", report, re.M), report
    context = ssl.create_default_context(cafile=str(work / "tls/ca.pem"))
    with urllib.request.urlopen(f"https://{NAMES[0]}/", context=context, timeout=20) as page:
        assert '<div id="root">' in page.read().decode()
    found = services()
    assert set(found) == {"MidasServer", "MidasPostgres", "relay"}, found
    assert found["relay"]["DisplayName"] == f"eturnal_{relay}", found
    for service in found.values():
        assert service["State"] == "Running" and service["StartMode"] == "Auto", service
        # None of them may run with the rights of the system.
        assert service["StartName"] == rf"NT SERVICE\{service['Name']}", service
    assert sql("SHOW server_version").startswith(postgres), sql("SHOW server_version")


def guarded():
    """Secrets are for the administrators and at most for the server."""
    allowed = {"NT AUTHORITY\\SYSTEM", "BUILTIN\\Administrators"}
    files = [DATA / "server/server.env", *(DATA / "server/secrets").iterdir(), *(DATA / "server/backups").iterdir()]
    for file in [*files, DATA / "postgres/18", DATA / "postgres/18/postgresql.conf",
                 pathlib.Path(os.environ["ProgramFiles"], "eturnal/etc/eturnal.yml"), DATA / "relay/.erlang.cookie"]:
        entries = powershell(f"(Get-Acl '{file}').Access | ForEach-Object {{ $_.IdentityReference.Value }}")
        others = {name for name in entries if name not in allowed}
        service = {"postgres": "MidasPostgres", "eturnal": "ErlSrv|eturnal"}.get(
            "postgres" if DATA / "postgres" in file.parents else "eturnal" if file.name in ("eturnal.yml", ".erlang.cookie") else "", "MidasServer")
        assert all(re.search(service, name) and name.startswith("NT SERVICE\\") for name in others), (file, entries)
        if file.name in ("postgres.password", "database.password", "migrate.password", "server.env") or file.suffix == ".dump":
            assert file.name == "server.env" or not others, (file, entries)


def signed():
    """Everything of ours carries the signature; here nobody trusts it, but it is there and whole."""
    ours = [*folder.glob("setup-*.exe"), *(PROGRAMS / "Server").glob("*.exe"),
            *pathlib.Path(os.environ["ProgramData"], "Package Cache").glob("*/setup-*.exe"),
            *pathlib.Path(os.environ["ProgramData"], "Package Cache").glob("*/midas-server.msi")]
    assert len(ours) >= 7, ours
    for file in ours:
        about = powershell(f"Get-AuthenticodeSignature -LiteralPath '{file}' | ForEach-Object {{ \"$($_.Status)|"
                           "$($_.SignerCertificate.Subject)|$([bool]$_.TimeStamperCertificate)\" }")[0]
        assert about == "UnknownError|CN=MIDAS signing trial|True", (file, about)
    say(f"{len(ours)} of our files are signed and stamped")


def back_up():
    """The scheduled task makes a backup; then one of two devices is revoked."""
    sql("INSERT INTO midas.devices (tenant_id, id, name, kind, platform) SELECT id, gen_random_uuid(), called, 'server', "
        "'windows' FROM midas.tenants, unnest(ARRAY['A', 'B']) called; "
        "INSERT INTO midas.agent_credentials (fingerprint, tenant_id, device_id, expires_at) SELECT "
        "sha256(convert_to(name, 'UTF8')), tenant_id, id, now() + interval '1 day' FROM midas.devices")
    before = set(BACKUPS.glob("*.age"))
    assert len(before) == 1, before
    time.sleep(1)
    run("schtasks", "/run", "/tn", r"\MIDAS\Backup")
    for _ in range(120):
        new = set(BACKUPS.glob("*.age")) - before
        if new:
            break
        time.sleep(1)
    assert len(new) == 1, "the scheduled task made no backup"
    sql("UPDATE midas.agent_credentials SET revoked_at = now() WHERE fingerprint = sha256('B'); "
        "UPDATE midas.devices SET enrollment = 'revoked' WHERE name = 'B'")
    for _ in range(90):
        if any((BACKUPS / "revoked").glob("*.json")):
            break
        time.sleep(1)
    assert len(list((BACKUPS / "revoked").glob("*.json"))) == 1, "the revocation was not noted"
    say("the scheduled task made a backup, and a later revocation is noted beside it")
    return new.pop()


def update_agent(authority):
    """An installed agent goes through good and bad releases, signed by somebody this machine trusts."""
    run("powershell", "-NoProfile", "-Command", f"Import-Certificate -FilePath '{folder / 'signing.cer'}' "
        "-CertStoreLocation Cert:\\LocalMachine\\Root | Out-Null")
    token = "midas-enroll-" + secrets.token_hex(32)
    digest = hashlib.sha256(b"enrollment-token\0" + token.encode()).hexdigest()
    sql("INSERT INTO midas.enrollment_tokens (digest, id, tenant_id, platform, kind, preapproved, expires_at) "
        f"SELECT '\\x{digest}', gen_random_uuid(), id, 'windows', 'workstation', true, now() + interval '1 hour' FROM midas.tenants")
    (work / "token").write_text(token, encoding="ascii")
    installed = run("msiexec", "/i", folder / "agent-0.1.0.msi", "/qn", "/l*v", work / "agent.log", f"MIDAS_SERVER={NAMES[1]}",
                    f"MIDAS_SERVER_CA={authority}", f"MIDAS_TOKEN_FILE={work / 'token'}", "MIDAS_KIND=workstation", check=False)
    assert installed.returncode == 0, read(work / "agent.log")[-6000:]
    files = DATA / "server/data/packages/agent-releases"
    name = os.environ["COMPUTERNAME"]
    trial_releases.follow(folder, folder / "foreign.release", name, sql, lambda file, sha256: shutil.copy(file, files / sha256), say)
    assert run("schtasks", "/query", "/tn", r"\MIDAS\Agent return", check=False).returncode, "the task stayed"
    # The old agent is at work again a little before its installation has ended.
    for _ in range(60):
        code = powershell("(Get-ItemProperty HKLM:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\* | "
                          "Where-Object DisplayName -eq 'MIDAS Agent').PSChildName")
        if len(code) == 1 and run("msiexec", "/x", code[0], "/qn", check=False).returncode == 0:
            break
        time.sleep(1)
    else:
        raise RuntimeError(f"the agent could not be removed: {code}")
    sql("DELETE FROM midas.agent_updates; UPDATE midas.devices SET agent_package = NULL")


def trial():
    with open(r"C:\Windows\System32\drivers\etc\hosts", "a", encoding="ascii") as hosts:
        hosts.write("\n" + "".join(f"127.0.0.1 {name}\n" for name in NAMES))
    tls = trial_certificates.make(work / "tls", NAMES[:2], OPENSSL)
    address = powershell("(Get-NetIPConfiguration | Where-Object { $_.IPv4DefaultGateway } | "
                         "Select-Object -First 1).IPv4Address.IPAddress")[0]
    settings = work / "setup.toml"

    def configure(certificate):
        settings.write_text(
            f'web_host = "{NAMES[0]}"\nagent_host = "{NAMES[1]}"\n[certificate]\n'
            f"cert = '{tls / certificate}.pem'\nkey = '{tls / certificate}.key'\nca = '{tls / 'ca.pem'}'\n"
            f'[relay]\nhost = "{NAMES[2]}"\naddress = "{address}"\n'
            f"[audit]\nfolder = '{OUTSIDE}'\n[backup]\nfolder = '{BACKUPS}'\n", encoding="utf-8")

    install = [SETUP, "install", "--config", settings]
    setup("0.1.0")
    say("setup.exe finished")
    signed()
    found = services()
    assert {name: entry["State"] for name, entry in found.items()} == {"MidasServer": "Stopped", "MidasPostgres": "Stopped"}, found
    OUTSIDE.mkdir()
    BACKUPS.mkdir()
    run("icacls", OUTSIDE, "/grant", r"NT SERVICE\MidasServer:(OI)(CI)M")
    configure("other")
    refused(install, "does not cover midas.example.test")
    configure("server")
    said = [run(*install).stdout for _ in range(2)]
    links = [re.search(r"^https://midas\.example\.test/#setup=[0-9a-f]{64}\r?$", text, re.M).group() for text in said]
    assert links[0] != links[1]
    recovery = re.search(r"^ +recovery key: (AGE-SECRET-KEY-1[0-9A-Z]+)\r?$", said[0], re.M).group(1)
    server_key = re.search(r"^ +server's key: (\S+)\r?$", said[0], re.M).group(1)
    assert "AGE-SECRET-KEY" not in said[1], "the key is shown only once"
    healthy("0.1.0", "18.6", "1.12.2")
    guarded()
    commands = powershell("Get-CimInstance Win32_Process | Where-Object { $_.Name -match 'erl' } | "
                          "ForEach-Object { \"$($_.CommandLine)\" }")
    assert commands and not any("setcookie" in command for command in commands), commands
    rules = run("netsh", "advfirewall", "firewall", "show", "rule", "name=MIDAS web panel").stdout
    assert "443" in rules, rules
    sql("INSERT INTO midas.tenants (id, name) VALUES (gen_random_uuid(), 'Trial')")
    sql("INSERT INTO midas.tenant_audit (tenant_id, action, outcome, details) "
        "SELECT id, 'device.refresh', 'success', '{}' FROM midas.tenants, generate_series(1, 5)")
    evidence()
    authority = (DATA / "server/agent-ca.pem").read_bytes()
    say("installed, configured and checked")

    # The way they come back with the machine: the server pulls its database along.
    for name in ["MidasServer", "MidasPostgres"]:
        run("powershell", "-NoProfile", "-Command", f"Stop-Service {name}")
    run("powershell", "-NoProfile", "-Command", "Start-Service MidasServer")
    for _ in range(30):
        if run(SETUP, "check", check=False).returncode == 0:
            break
        time.sleep(1)
    healthy("0.1.0", "18.6", "1.12.2")
    say("back after a restart of the services")

    setup("0.1.1")
    healthy("0.1.1", "18.7", "1.12.3")
    guarded()
    assert sql("SELECT to_regclass('midas.installer_trial') IS NOT NULL") == "t"
    assert sql("SELECT name FROM midas.tenants") == "Trial"
    assert len(list((DATA / "server/backups").glob("midas-*.dump"))) == 1
    assert (DATA / "server/agent-ca.pem").read_bytes() == authority
    say("upgraded with PostgreSQL, the relay, a migration and a backup")

    update_agent(tls / "ca.pem")

    code = setup("0.1.2", check=False)
    assert code not in (0, 3010), "the broken upgrade was accepted"
    output = "".join(read(file) for file in work.glob("setup-0.1.2*.log"))
    assert "division by zero" in output, output[-8000:]
    for _ in range(60):
        if run(SETUP, "check", check=False).returncode == 0:
            break
        time.sleep(1)
    healthy("0.1.1", "18.7", "1.12.3")
    assert sql("SELECT to_regclass('midas.half_done') IS NULL") == "t"
    assert sql("SELECT name FROM midas.tenants") == "Trial"
    say("a failed upgrade brought the previous version back by itself")
    evidence()
    newest = back_up()
    sql("ALTER TABLE midas.tenant_audit DISABLE TRIGGER audit_immutable; "
        "DELETE FROM midas.tenant_audit WHERE sequence > 3; "
        "ALTER TABLE midas.tenant_audit ENABLE TRIGGER audit_immutable")
    assert "CUT SHORT" in evidence(clean=False)
    say("a shortened log was noticed with the outside copies")

    setup("0.1.1", "/uninstall")
    assert not {"MidasServer", "MidasPostgres"} & set(services()), services()
    assert not SETUP.exists() and (DATA / "server/setup.toml").exists() and (DATA / "postgres/18/PG_VERSION").exists()
    assert run("schtasks", "/query", "/tn", r"\MIDAS\Backup", check=False).returncode, "the task stayed"
    say("removed; the data stayed")

    # What a new machine would have: nothing of the old one, not even the relay.
    [uninstaller] = pathlib.Path(os.environ["ProgramFiles"], "eturnal").glob("unins*.exe")
    run(uninstaller, "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART")
    for attempt in range(60):
        try:
            if "relay" not in services():
                shutil.rmtree(DATA)
                break
        except OSError as error:  # a program that is just ending still holds its log
            print(f"attempt {attempt}: {error}", flush=True)
        time.sleep(1)
    assert not DATA.exists(), "the old data could not be removed"
    setup("0.1.1")
    key = work / "recovery.key"
    key.write_text(recovery + "\n", encoding="utf-8")
    restore = [SETUP, "restore", "--from", newest, "--key-file", key, "--signed-by"]
    refused([*restore, "A" * 43 + "="], "not made by the server")
    run(*restore, server_key)
    healthy("0.1.1", "18.7", "1.12.3")
    guarded()
    refused([*restore, server_key], "already set up")
    assert (DATA / "server/agent-ca.pem").read_bytes() == authority
    assert sql("SELECT name FROM midas.tenants") == "Trial"
    assert sql("SELECT enrollment FROM midas.devices WHERE name IN ('A', 'B') ORDER BY name") == "active\nrevoked"
    assert sql("SELECT count(*) FROM midas.emergency_stops WHERE tenant_id IS NULL AND lifted_at IS NULL") == "1"
    verify = [SETUP, "audit", "verify", "--checkpoints", OUTSIDE, "--key", server_key]
    for _ in range(90):
        report = run(*verify, check=False).stdout
        if "SET BACK" in report:
            break
        time.sleep(1)
    number = re.search(r"^SET BACK +checkpoint (\d+) ", report, re.M).group(1)
    run(*verify, "--restored", number)
    say("the emptied machine is the same server again; the revoked device stays revoked")

    trial_customer.leave(lambda *arguments: run(SETUP, *arguments).stdout,
                         lambda arguments, reason: refused([SETUP, *arguments], reason), read, work / "customer.jsonl", sql,
                         [*verify[1:], "--restored", number], say)
    healthy("0.1.1", "18.7", "1.12.3")


def diagnose():
    for file in [DATA / "agent/agent-update/install.log", DATA / "agent/logs/agent.log"]:
        if file.is_file():
            print(f"--- {file}\n{read(file)[-9000:]}", flush=True)
    found = services()
    print(json.dumps(found, indent=1), flush=True)
    relay = pathlib.Path(os.environ["ProgramFiles"], "eturnal")
    tool = next(relay.glob("erts-*/bin/erlsrv.exe"), None)
    if tool and "relay" in found and found["relay"]["State"] != "Running":
        name = found["relay"]["DisplayName"]
        print(run(tool, "list", name, check=False).stdout, flush=True)
        run(tool, "set", name, "-debugtype", "reuse", "-workdir", DATA / "relay", check=False)
        run(tool, "start", name, check=False)
        time.sleep(8)
        for file in (DATA / "relay").glob("*.debug*"):
            print(f"--- {file}\n{read(file)[-6000:]}", flush=True)
    for file in [*(DATA / "server/data/logs").glob("*.log"), *(DATA / "postgres/18/log").glob("*"),
                 *(DATA / "relay/log").glob("*"), *work.glob("*.log")]:
        if file.is_file():
            print(f"--- {file}\n{read(file)[-5000:]}", flush=True)
    for name in ["System", "Application"]:
        events = run("powershell", "-NoProfile", "-Command",
                     f"Get-WinEvent -LogName {name} -MaxEvents 60 | Where-Object {{ $_.LevelDisplayName -ne 'Information' }} | "
                     "Select-Object -First 20 | Format-List TimeCreated, ProviderName, Message", check=False).stdout
        print(f"--- {name} events\n{events[-6000:]}", flush=True)


sys.stdout.reconfigure(encoding="utf-8", errors="replace")
started = time.monotonic()
if os.environ.get("GITHUB_ACTIONS") != "true":
    raise SystemExit("this trial installs a whole server and runs only on CI machines")
if sys.argv[1] == "build":
    build()
else:
    try:
        trial()
    except Exception:
        diagnose()
        raise
