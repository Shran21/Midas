"""Installs and upgrades the whole server on every supported Linux system.

Each system runs with its own systemd in a throwaway container and gets its packages from a
signed trial repository; PostgreSQL and eturnal come from their real ones. Only for CI.
"""

import concurrent.futures
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import time

SYSTEMS = {
    "debian:12": "apt",
    "debian:13": "apt",
    "ubuntu:24.04": "apt",
    "ubuntu:26.04": "apt",
    "rockylinux/rockylinux:9": "dnf",
    "rockylinux/rockylinux:10": "dnf",
}
APT_BASE = """FROM {image}
RUN apt-get update && apt-get install -y --no-install-recommends systemd systemd-sysv dbus procps \\
    && rm -f /usr/sbin/policy-rc.d
CMD ["/sbin/init"]
"""
DNF_BASE = """FROM {image}
RUN dnf install -y systemd procps-ng
CMD ["/sbin/init"]
"""
NAMES = ["midas.example.test", "agents.example.test", "relay.example.test"]
EXTRA = {
    "0.1.1": {"999912310001_trial.sql": "CREATE TABLE midas.installer_trial (id integer);\n"},
    "0.1.2": {
        "999912310001_trial.sql": "CREATE TABLE midas.installer_trial (id integer);\n",
        "999912310002_broken.sql": "CREATE TABLE midas.half_done (id integer);\nSELECT 1 / 0;\n",
    },
}
work = pathlib.Path(tempfile.mkdtemp(prefix="midas-install-"))
root = pathlib.Path.cwd()


def run(*command, check=True, **options):
    result = subprocess.run([str(part) for part in command], capture_output=True, text=True, **options)
    if check and result.returncode:
        raise RuntimeError(f"{command[:4]} failed:\n{result.stdout[-6000:]}\n{result.stderr[-6000:]}")
    return result


def build_packages():
    """The current version, one with a further migration and one whose migration fails."""
    packages = work / "packages"
    build = [sys.executable, root / ".github/scripts/build-packages.py", "--output", packages,
             "--target", root / "target/portable"]
    subprocess.run([str(part) for part in build], check=True)
    yield "0.1.0", packages
    for version, migrations in EXTRA.items():
        source = work / f"source-{version}"
        source.mkdir()
        archive = subprocess.run(["git", "archive", "HEAD"], capture_output=True, check=True).stdout
        subprocess.run(["tar", "-x", "-C", str(source)], input=archive, check=True)
        shutil.copytree(root / "web-panel/dist", source / "web-panel/dist")
        manifest = source / "Cargo.toml"
        text = manifest.read_text(encoding="utf-8")
        if text.count('\nversion = "0.1.0"\n') != 1:
            raise SystemExit("the workspace version is not 0.1.0 any more; adapt the trial versions")
        manifest.write_text(text.replace('\nversion = "0.1.0"\n', f'\nversion = "{version}"\n'),
                            encoding="utf-8")
        for name, sql in migrations.items():
            (source / "server/migrations" / name).write_text(sql, encoding="utf-8")
        run("cargo", "update", "--workspace", "--offline", cwd=source)
        subprocess.run([str(part) for part in build + ["--source", source]], check=True)
        yield version, packages


def make_repositories():
    os.environ["GNUPGHOME"] = str(work / "gnupg")
    (work / "gnupg").mkdir(mode=0o700)
    run("gpg", "--batch", "--passphrase", "", "--quick-generate-key", "MIDAS trial repository",
        "rsa4096", "sign", "2d")
    listing = run("gpg", "--list-keys", "--with-colons").stdout
    fingerprint = re.search(r"^fpr:+([0-9A-F]{40}):", listing, re.M).group(1)
    for version, packages in build_packages():
        print(run(sys.executable, root / ".github/scripts/build-repository.py", "--packages", packages,
                  "--output", work / f"repository-{version}", "--key", fingerprint).stdout, flush=True)
    return fingerprint


def make_certificates():
    folder = work / "tls"
    folder.mkdir()
    curve = ["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes"]
    run("openssl", "req", "-x509", *curve, "-keyout", "ca.key", "-out", "ca.pem", "-days", "3",
        "-subj", "/CN=Trial CA", "-addext", "keyUsage=critical,keyCertSign", cwd=folder)
    for name, hosts in {"server": NAMES[:2], "other": ["other.example.test"]}.items():
        run("openssl", "req", *curve, "-keyout", f"{name}.key", "-out", f"{name}.csr",
            "-subj", f"/CN={hosts[0]}", cwd=folder)
        (folder / f"{name}.ext").write_text(
            "subjectAltName=" + ",".join(f"DNS:{host}" for host in hosts)
            + "\nbasicConstraints=critical,CA:FALSE\n")
        run("openssl", "x509", "-req", "-in", f"{name}.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
            "-CAcreateserial", "-days", "3", "-extfile", f"{name}.ext", "-out", f"{name}.pem", cwd=folder)
    (folder / "ca.key").unlink()
    return folder


class Machine:
    def __init__(self, image, family, fingerprint, certificates):
        self.image, self.family, self.fingerprint = image, family, fingerprint
        self.name = "midas-trial-" + re.sub(r"\W", "-", image)
        self.repository = work / self.name
        base = APT_BASE if family == "apt" else DNF_BASE
        run("docker", "build", "-t", self.name, "-", input=base.format(image=image))
        self.offer("0.1.0")
        run("docker", "run", "-d", "--name", self.name, "--privileged", "--cgroupns=private",
            "--tmpfs", "/run", "--tmpfs", "/run/lock", "-e", "container=docker",
            *(f"--add-host={host}:127.0.0.1" for host in NAMES),
            "-v", f"{self.repository}:/repository:ro", "-v", f"{certificates}:/tls:ro", self.name)
        self.booted()

    def say(self, text):
        print(f"{self.image}: {text}", flush=True)

    def shell(self, command, check=True, text=None):
        return run("docker", "exec", "-i", self.name, "sh", "-c", command, check=check, input=text)

    def booted(self):
        for _ in range(60):
            state = self.shell("systemctl is-system-running", check=False).stdout.strip()
            if state in ("running", "degraded"):
                return
            time.sleep(1)
        raise RuntimeError(f"systemd did not start: {state}")

    def offer(self, version):
        """Swaps the contents of the repository the machine already knows."""
        self.repository.mkdir(exist_ok=True)
        run("rsync", "-a", "--delete", f"{work}/repository-{version}/", f"{self.repository}/")
        run("chmod", "-R", "a+rX", self.repository)

    def refused(self, command, reason):
        result = self.shell(command, check=False)
        output = result.stdout + result.stderr
        if result.returncode == 0 or not re.search(reason, output, re.I):
            raise RuntimeError(f"{command!r} was not refused for {reason!r}:\n{output[-4000:]}")

    def sql(self, statement):
        return self.shell("cd / && runuser -u postgres -- psql -X -At -v ON_ERROR_STOP=1 -d midas -f -",
                          text=statement).stdout.strip()

    def installed(self):
        query = ("dpkg-query -W -f '${Version}' midas-server" if self.family == "apt"
                 else "rpm -q --qf '%{VERSION}-%{RELEASE}' midas-server")
        result = self.shell(query, check=False)
        return result.stdout.strip() if result.returncode == 0 else ""

    def healthy(self, version):
        assert self.installed().startswith(version), self.installed()
        assert self.shell("systemctl is-active midas-server").stdout.strip() == "active"
        report = self.shell("midas-setup check").stdout
        for part in ["database", "web panel", "agents' listener", "relay"]:
            assert re.search(rf"^ok +{part}$", report, re.M), report
        page = self.shell("curl -fsS --cacert /tls/ca.pem https://midas.example.test/").stdout
        assert '<div id="root">' in page, page

    def trial(self):
        started = time.monotonic()
        script = "sh /repository/install-server.sh --repository file:///repository --fingerprint "
        self.refused(script + "0" * 40, "not the expected one")
        self.refused(script.replace("file:///", "http://") + self.fingerprint, "must be an https")
        for package in [*self.repository.glob("apt/pool/main/midas-server_*"),
                        *self.repository.glob("rpm/midas-server-*")]:
            with open(package, "r+b") as file:
                file.seek(-64, os.SEEK_END)
                byte = file.read(1)
                file.seek(-64, os.SEEK_END)
                file.write(bytes([byte[0] ^ 1]))
        self.refused(script + self.fingerprint, "hash sum mismatch|unexpected|checksum|signature|digest")
        assert not self.installed(), "a tampered package got installed"
        self.offer("0.1.0")
        self.shell(script + self.fingerprint)
        self.say(f"packages installed after {time.monotonic() - started:.0f} s")

        address = run("docker", "inspect", "-f", "{{.NetworkSettings.Networks.bridge.IPAddress}}",
                      self.name).stdout.strip()
        settings = (f'web_host = "{NAMES[0]}"\nagent_host = "{NAMES[1]}"\n[certificate]\n'
                    'cert = "/tls/CERT.pem"\nkey = "/tls/CERT.key"\nca = "/tls/ca.pem"\n'
                    f'[relay]\nhost = "{NAMES[2]}"\naddress = "{address}"\n')
        install = "midas-setup install --config /root/setup.toml"
        self.shell("cat > /root/setup.toml", text=settings.replace("CERT", "other"))
        self.refused(install, "does not cover midas.example.test")
        assert self.shell("systemctl is-active midas-server", check=False).stdout.strip() != "active"
        self.shell("cat > /root/setup.toml", text=settings.replace("CERT", "server"))
        links = [re.search(r"^https://midas\.example\.test/#setup=[0-9a-f]{64}$",
                           self.shell(install).stdout, re.M).group() for _ in range(2)]
        assert links[0] != links[1]
        self.healthy("0.1.0")
        for file, owner in {"server.env": "root:root 600", "secrets/migrate.password": "root:root 600",
                            "secrets/auth.key": "midas:midas 400", "secrets/tls.key": "midas:midas 400",
                            "secrets/agent-ca.key": "midas:midas 400"}.items():
            found = self.shell(f"stat -c '%U:%G %a' /etc/midas/{file}").stdout.strip()
            assert found == owner, (file, found)
        assert self.sql("SELECT count(*) FROM pg_authid WHERE rolname LIKE 'midas_%' AND rolcanlogin "
                        "AND rolpassword LIKE 'SCRAM-SHA-256$%'") == "2"
        self.sql("INSERT INTO midas.tenants (id, name) VALUES (gen_random_uuid(), 'Trial')")
        authority = self.shell("sha256sum /etc/midas/agent-ca.pem /etc/midas/secrets/*").stdout
        self.say("installed, configured and checked")

        run("docker", "restart", self.name)
        self.booted()
        for _ in range(30):
            if self.shell("midas-setup check", check=False).returncode == 0:
                break
            time.sleep(1)
        self.healthy("0.1.0")
        self.say("back after a restart of the machine")

        upgrade = ("apt-get update && apt-get install -y midas-server" if self.family == "apt"
                   else "dnf upgrade -y --refresh midas-server")
        backups = "ls /var/backups/midas/midas-*.dump | wc -l"
        self.offer("0.1.1")
        self.shell("export DEBIAN_FRONTEND=noninteractive; " + upgrade)
        self.healthy("0.1.1")
        assert self.sql("SELECT to_regclass('midas.installer_trial') IS NOT NULL") == "t"
        assert self.sql("SELECT name FROM midas.tenants") == "Trial"
        assert self.shell(backups).stdout.strip() == "1"
        assert self.shell("sha256sum /etc/midas/agent-ca.pem /etc/midas/secrets/*").stdout == authority
        self.say("upgraded with a migration and a backup")

        self.offer("0.1.2")
        broken = self.shell("export DEBIAN_FRONTEND=noninteractive; " + upgrade, check=False)
        output = broken.stdout + broken.stderr
        assert "division by zero" in output and "is unchanged" in output, output[-4000:]
        assert self.family != "apt" or broken.returncode, "apt did not notice the failure"
        assert self.shell("systemctl is-active midas-server", check=False).stdout.strip() == "inactive"
        assert self.sql("SELECT to_regclass('midas.half_done') IS NULL") == "t"
        back = ("apt-get install -y --allow-downgrades midas-server=0.1.1-1" if self.family == "apt"
                else "dnf downgrade -y midas-server-0.1.1")
        self.shell("export DEBIAN_FRONTEND=noninteractive; " + back)
        self.healthy("0.1.1")
        assert self.sql("SELECT name FROM midas.tenants") == "Trial"
        self.say(f"went back after a failed upgrade; {time.monotonic() - started:.0f} s in all")

    def diagnose(self):
        for command in ["systemctl --failed --no-pager", "journalctl -b --no-pager -n 120",
                        "ls -la /etc/midas /etc/midas/secrets /etc/eturnal.yml"]:
            result = self.shell(command, check=False)
            print(f"--- {self.image}: {command}\n{result.stdout[-9000:]}{result.stderr[-2000:]}", flush=True)


def attempt(image, family, fingerprint, certificates):
    machine = None
    try:
        machine = Machine(image, family, fingerprint, certificates)
        machine.trial()
        return None
    except Exception as error:  # every system is reported, not only the first that fails
        print(f"=== {image} FAILED: {type(error).__name__}: {error}", flush=True)
        if machine:
            machine.diagnose()
        return image
    finally:
        run("docker", "rm", "-f", "midas-trial-" + re.sub(r"\W", "-", image), check=False)


if os.environ.get("GITHUB_ACTIONS") != "true":
    raise SystemExit("this trial installs whole systems and runs only on CI machines")
key = make_repositories()
tls = make_certificates()
with concurrent.futures.ThreadPoolExecutor(3) as pool:
    failed = [image for image in pool.map(
        lambda system: attempt(*system, key, tls), SYSTEMS.items()) if image]
if failed:
    raise SystemExit("failed: " + ", ".join(failed))
