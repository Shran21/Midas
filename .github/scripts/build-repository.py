"""Makes signed apt and dnf repositories out of a folder of packages.

    build-repository.py --packages <folder> --output <folder> --key <fingerprint>

The private key stays in the caller's GnuPG; only its public half is written out. Needs
apt-ftparchive, createrepo_c, rpmsign and gpg.
"""

import argparse
import gzip
import pathlib
import shutil
import subprocess

arguments = argparse.ArgumentParser()
arguments.add_argument("--packages", type=pathlib.Path, required=True)
arguments.add_argument("--output", type=pathlib.Path, required=True)
arguments.add_argument("--key", required=True)
options = arguments.parse_args()
root = options.output.resolve()
if root.exists() and any(root.iterdir()):
    raise SystemExit(f"{root} is not empty")


def run(*command, cwd=None):
    return subprocess.run(
        [str(part) for part in command], cwd=cwd, check=True, stdout=subprocess.PIPE
    ).stdout


def sign(*command):
    run("gpg", "--batch", "--yes", "--local-user", options.key, "--digest-algo", "SHA256", *command)


debs = sorted(options.packages.glob("*.deb"))
rpms = sorted(options.packages.glob("*.rpm"))
if not debs or not rpms:
    raise SystemExit("both .deb and .rpm packages are needed")

apt = root / "apt"
index = apt / "dists/stable/main/binary-amd64"
pool = apt / "pool/main"
index.mkdir(parents=True)
pool.mkdir(parents=True)
for package in debs:
    shutil.copy(package, pool)
listing = run("apt-ftparchive", "packages", "pool", cwd=apt)
(index / "Packages").write_bytes(listing)
(index / "Packages.gz").write_bytes(gzip.compress(listing, mtime=0))
fields = {"Origin": "MIDAS", "Label": "MIDAS", "Suite": "stable", "Codename": "stable",
          "Architectures": "amd64", "Components": "main"}
settings = [part for name, value in fields.items()
            for part in ("-o", f"APT::FTPArchive::Release::{name}={value}")]
suite = apt / "dists/stable"
release = run("apt-ftparchive", *settings, "release", "dists/stable", cwd=apt)
(suite / "Release").write_bytes(release)
sign("--output", suite / "InRelease", "--clearsign", suite / "Release")
sign("--output", suite / "Release.gpg", "--armor", "--detach-sign", suite / "Release")

rpm = root / "rpm"
rpm.mkdir()
for package in rpms:
    copy = shutil.copy(package, rpm)
    run("rpmsign", "--define", f"_gpg_name {options.key}", "--addsign", copy)
run("createrepo_c", "--quiet", rpm)
sign("--armor", "--detach-sign", rpm / "repodata/repomd.xml")

(root / "midas.asc").write_bytes(run("gpg", "--batch", "--armor", "--export", options.key))
shutil.copy(options.packages / "install-server.sh", root)
print(f"{root}: {len(debs)} deb, {len(rpms)} rpm")
