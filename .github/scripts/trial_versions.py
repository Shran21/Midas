"""Source trees of later versions for the installation trials: one brings a further migration,
the next one a migration that fails."""

import pathlib
import shutil
import subprocess

TRIAL = {"999912310001_trial.sql": "CREATE TABLE midas.installer_trial (id integer);\n"}
BROKEN = {"999912310002_broken.sql": "CREATE TABLE midas.half_done (id integer);\nSELECT 1 / 0;\n"}
LATER = {"0.1.1": TRIAL, "0.1.2": TRIAL | BROKEN}


def make(version, folder):
    root = pathlib.Path.cwd()
    folder.mkdir(parents=True)
    archive = subprocess.run(["git", "archive", "HEAD"], capture_output=True, check=True).stdout
    subprocess.run(["tar", "-x", "-C", str(folder)], input=archive, check=True)
    shutil.copytree(root / "web-panel/dist", folder / "web-panel/dist")
    manifest = folder / "Cargo.toml"
    text = manifest.read_text(encoding="utf-8")
    if text.count('\nversion = "0.1.0"\n') != 1:
        raise SystemExit("the workspace version is not 0.1.0 any more; adapt the trial versions")
    manifest.write_text(text.replace('\nversion = "0.1.0"\n', f'\nversion = "{version}"\n'),
                        encoding="utf-8", newline="\n")
    for name, sql in LATER[version].items():
        (folder / "server/migrations" / name).write_text(sql, encoding="utf-8", newline="\n")
    subprocess.run(["cargo", "update", "--workspace", "--offline"], cwd=folder, check=True)
    return folder
