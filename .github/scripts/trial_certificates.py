"""Short-lived certificates for the installation trials, made with the openssl program."""

import subprocess


def make(folder, hosts, openssl="openssl"):
    """`server.pem` covers the hosts, `other.pem` some other name; both lead to `ca.pem`."""

    def run(*command):
        result = subprocess.run([str(openssl), *command], cwd=folder, capture_output=True, text=True)
        if result.returncode:
            raise RuntimeError(f"openssl {command[0]}: {result.stderr[-2000:]}")

    folder.mkdir(parents=True)
    curve = ["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes"]
    run("req", "-x509", *curve, "-keyout", "ca.key", "-out", "ca.pem", "-days", "3",
        "-subj", "/CN=Trial CA", "-addext", "keyUsage=critical,keyCertSign")
    for name, names in {"server": hosts, "other": ["other.example.test"]}.items():
        run("req", *curve, "-keyout", f"{name}.key", "-out", f"{name}.csr", "-subj", f"/CN={names[0]}")
        (folder / f"{name}.ext").write_text(
            "subjectAltName=" + ",".join(f"DNS:{host}" for host in names)
            + "\nbasicConstraints=critical,CA:FALSE\n")
        run("x509", "-req", "-in", f"{name}.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
            "-CAcreateserial", "-days", "3", "-extfile", f"{name}.ext", "-out", f"{name}.pem")
    (folder / "ca.key").unlink()
    return folder
