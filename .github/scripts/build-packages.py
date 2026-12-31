"""Builds the Linux packages of the server and the agent.

The programs are compiled in a Rocky Linux 9 container: its C library is the oldest of all
supported systems, so the same files run on every one of them.
"""

import argparse
import os
import pathlib
import shutil
import subprocess
import sys

IMAGE = "rockylinux/rockylinux:9"
TOOLCHAIN = "1.99.1-x86_64-unknown-linux-gnu"
PROGRAMS = {"midas-server": "server", "midas-agent-linux": "agent/agent-linux",
            "midas-agent-linux-desktop": "agent/agent-linux-desktop"}
NEWEST_GLIBC = (2, 34)

arguments = argparse.ArgumentParser()
arguments.add_argument("--output", type=pathlib.Path, required=True)
arguments.add_argument("--source", type=pathlib.Path, default=pathlib.Path("."))
arguments.add_argument("--target", type=pathlib.Path, default=pathlib.Path("target/portable"))
options = arguments.parse_args()
output, source, target = (path.resolve() for path in (options.output, options.source, options.target))
home = pathlib.Path.home()


def run(*command, **options):
    subprocess.run([str(part) for part in command], check=True, cwd=source, **options)


if not (source / "web-panel/dist/index.html").exists():
    raise SystemExit("build the web panel first: pnpm build")
target.mkdir(parents=True, exist_ok=True)
owner = f"{target.stat().st_uid}:{target.stat().st_gid}"
script = f"""
set -e
dnf install -y -q --enablerepo=crb gcc gcc-c++ make perl gtk4-devel gstreamer1-devel gstreamer1-plugins-base-devel >/dev/null
cargo build --release --locked --target-dir /target -p midas-server --bins -p midas-agent-linux -p midas-agent-linux-desktop
chown -R {owner} /target /cargo
"""
run(
    "docker", "run", "--rm",
    "-v", f"{source}:/source", "-w", "/source",
    "-v", f"{target}:/target", "-v", f"{home}/.cargo:/cargo",
    "-v", f"{home}/.rustup/toolchains/{TOOLCHAIN}:/toolchain:ro",
    "-e", "CARGO_HOME=/cargo", "-e", "PATH=/toolchain/bin:/usr/bin:/bin",
    # The public keys the agents accept releases from; without them they never replace themselves.
    "-e", "MIDAS_RELEASE_KEYS=" + os.environ.get("MIDAS_RELEASE_KEYS", ""),
    IMAGE, "sh", "-c", script,
)

release = target / "release"
for program in ["midas-server", "midas-setup", "midas-agent-linux", "midas-agent-desktop"]:
    symbols = subprocess.run(
        ["objdump", "-T", release / program], capture_output=True, text=True, check=True
    ).stdout
    needed = max(
        tuple(int(part) for part in word.strip("()").removeprefix("GLIBC_").split(".")[:2])
        for word in symbols.split()
        if word.strip("()").startswith("GLIBC_2")
    )
    if needed > NEWEST_GLIBC:
        raise SystemExit(f"{program} needs glibc {needed}")

output.mkdir(parents=True, exist_ok=True)
for package, directory in PROGRAMS.items():
    # The packages carry the licences of everything that is compiled into them.
    generated = source / directory / "packaging/generated"
    generated.mkdir(exist_ok=True)
    subprocess.run([sys.executable, str(pathlib.Path(__file__).with_name("sbom.py")), "notices",
                    "--output", str(generated / "THIRD-PARTY-NOTICES.txt"),
                    *(["--panel"] if package == "midas-server" else []), f"{package}=x86_64-unknown-linux-gnu"], check=True)
    shutil.copy(source / "LICENSE", generated)
    run("cargo", "deb", "--no-build", "--no-strip", "--locked", "-p", package, "--output", output,
        env=dict(os.environ, CARGO_TARGET_DIR=str(target)))
    run("cargo", "generate-rpm", "-p", directory, "--target-dir", target, "--output", output)
shutil.copy(source / "server/packaging/install-server.sh", output)
for file in sorted(output.iterdir()):
    print(file.name, file.stat().st_size)
