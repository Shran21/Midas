"""Packs the complete source of a release: the committed files and every Rust package the lock
file names, so that the programs can be built again without the registry.

    source-package.py --output <folder>

The same commit gives the same file, byte for byte.
"""

import argparse
import io
import lzma
import pathlib
import subprocess
import tarfile
import tempfile

VENDOR = """
# Added to the source package: the Rust packages come from the folder "vendor".
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "vendor"
"""

arguments = argparse.ArgumentParser()
arguments.add_argument("--output", type=pathlib.Path, required=True)
options = arguments.parse_args()


def run(*command, cwd=None):
    return subprocess.run(command, cwd=cwd, check=True, stdout=subprocess.PIPE).stdout


version = next(line.split('"')[1] for line in pathlib.Path("Cargo.toml").read_text(encoding="utf-8").splitlines()
               if line.startswith("version = "))
time = int(run("git", "log", "-1", "--format=%ct"))
name = f"midas-{version}-source"
with tempfile.TemporaryDirectory(prefix="midas-source-") as folder:
    root = pathlib.Path(folder, name)
    root.mkdir()
    with tarfile.open(fileobj=io.BytesIO(run("git", "archive", "HEAD"))) as archive:
        archive.extractall(root, filter="data")
    run("cargo", "vendor", "--locked", "--versioned-dirs", "vendor", cwd=root)
    with open(root / ".cargo/config.toml", "a", encoding="utf-8", newline="\n") as config:
        config.write(VENDOR)
    # Nothing may still have to be downloaded.
    run("cargo", "metadata", "--locked", "--offline", "--format-version", "1", cwd=root)
    (root / "COMMIT").write_bytes(run("git", "rev-parse", "HEAD"))
    options.output.mkdir(parents=True, exist_ok=True)
    target = options.output / f"{name}.tar.xz"
    with lzma.open(target, "wb", preset=6) as packed, tarfile.open(fileobj=packed, mode="w", format=tarfile.PAX_FORMAT) as archive:
        for path in sorted(root.rglob("*"), key=lambda path: path.relative_to(root).as_posix()):
            entry = archive.gettarinfo(path, f"{name}/{path.relative_to(root).as_posix()}")
            entry.uid = entry.gid = 0
            entry.uname = entry.gname = ""
            entry.mtime = time
            entry.mode = 0o755 if entry.isdir() or entry.mode & 0o100 else 0o644
            if entry.isfile():
                with open(path, "rb") as content:
                    archive.addfile(entry, content)
            else:
                archive.addfile(entry)
print(f"{target}: {target.stat().st_size >> 20} MiB")
