"""Writes down what a program is made of (CycloneDX 1.6) and the licence texts that go with it.

    sbom.py rust --package midas-server --target x86_64-unknown-linux-gnu --output <file>
    sbom.py panel --output <file>
    sbom.py bundled --output <file>          other people's programs inside the Windows setup
    sbom.py notices --output <file> [--panel] <package>=<target>...

The Rust list follows the graph Cargo resolved for the target. What only takes part in the build
is there as well, marked as excluded from the product.
"""

import argparse
import base64
import collections
import datetime
import hashlib
import json
import os
import pathlib
import re
import subprocess
import uuid

ROOT = pathlib.Path(__file__).resolve().parents[2]
LICENCES = ROOT / "server/packaging/licences"
# Built from its source into the programs, although Cargo only knows it as a tool of the build.
BUILT_IN = "openssl-src"
# What a licence text says of itself, for packages that come without one.
STANDARD = {"MIT": "Permission is hereby granted, free of charge", "Apache-2.0": "Apache License",
            "MPL-2.0": "Mozilla Public License", "ISC": "Permission to use, copy, modify, and"}
LICENCE = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense)", re.I)


def version():
    return next(line.split('"')[1] for line in (ROOT / "Cargo.toml").read_text(encoding="utf-8").splitlines()
                if line.startswith("version = "))


def document(name, components, dependencies, licence="AGPL-3.0-only"):
    """The same source gives the same file: the time is that of the commit."""
    seconds = int(os.environ.get("SOURCE_DATE_EPOCH") or subprocess.run(
        ["git", "log", "-1", "--format=%ct"], cwd=ROOT, capture_output=True, text=True, check=True).stdout)
    root = f"pkg:github/Shran21/Midas@v{version()}#{name}"
    body = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.6",
        "version": 1,
        "metadata": {
            "timestamp": datetime.datetime.fromtimestamp(seconds, datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
            "component": {"type": "application", "bom-ref": root, "name": name, "version": version(),
                          "licenses": [{"license": {"id": licence}}],
                          "externalReferences": [{"type": "vcs", "url": "https://github.com/Shran21/Midas"}]},
        },
        "components": sorted(components, key=lambda one: one["bom-ref"]),
        "dependencies": sorted(({"ref": root if ref is None else ref, "dependsOn": sorted(set(on))}
                                for ref, on in dependencies.items()), key=lambda one: one["ref"]),
    }
    digest = hashlib.sha256(json.dumps(body, sort_keys=True).encode()).digest()
    return {**body, "serialNumber": f"urn:uuid:{uuid.UUID(bytes=digest[:16], version=4)}"}


def licences(expression):
    # Old packages separate a choice with a slash.
    expression = (expression or "").replace("/", " OR ")
    return [{"expression": expression}] if expression else []


def rust(package, target):
    metadata = json.loads(subprocess.run(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target],
        cwd=ROOT, capture_output=True, check=True, encoding="utf-8").stdout)
    packages = {one["id"]: one for one in metadata["packages"]}
    nodes = {one["id"]: one for one in metadata["resolve"]["nodes"]}
    lock = (ROOT / "Cargo.lock").read_text(encoding="utf-8")
    checksums = {(name, number): checksum for name, number, checksum in re.findall(
        r'\[\[package\]\]\nname = "([^"]+)"\nversion = "([^"]+)"\nsource = "[^"]+"\nchecksum = "([0-9a-f]{64})"', lock)}
    [start] = [one["id"] for one in metadata["packages"] if one["name"] == package and one["source"] is None]
    # First everything that ends up in the program, then what only the build needs.
    scope = {start: "required"}
    queue = collections.deque([start])
    while queue:
        for dependency in nodes[queue.popleft()]["deps"]:
            normal = any(kind["kind"] is None for kind in dependency["dep_kinds"])
            macro = any("proc-macro" in kind for item in packages[dependency["pkg"]]["targets"] for kind in [item["kind"]])
            if normal and not macro and dependency["pkg"] not in scope:
                scope[dependency["pkg"]] = "required"
                queue.append(dependency["pkg"])
    queue = collections.deque(scope)
    while queue:
        for dependency in nodes[queue.popleft()]["deps"]:
            if all(kind["kind"] == "dev" for kind in dependency["dep_kinds"]) or dependency["pkg"] in scope:
                continue
            scope[dependency["pkg"]] = "excluded"
            queue.append(dependency["pkg"])

    for identity in scope:
        if packages[identity]["name"] == BUILT_IN:
            scope[identity] = "required"

    def reference(identity):
        one = packages[identity]
        return None if identity == start else f"pkg:cargo/{one['name']}@{one['version']}"

    components, dependencies, folders = [], {}, {}
    for identity, use in scope.items():
        one = packages[identity]
        dependencies[reference(identity)] = [
            reference(dependency["pkg"]) for dependency in nodes[identity]["deps"]
            if dependency["pkg"] in scope and any(kind["kind"] != "dev" for kind in dependency["dep_kinds"])]
        if identity == start:
            continue
        component = {"type": "library", "bom-ref": reference(identity), "name": one["name"], "version": one["version"],
                     "scope": use, "licenses": licences(one["license"])}
        if checksum := checksums.get((one["name"], one["version"])):
            component["purl"] = reference(identity)
            component["hashes"] = [{"alg": "SHA-256", "content": checksum}]
        elif one["source"] is not None:
            raise SystemExit(f"{one['name']} {one['version']} has no checksum in Cargo.lock")
        if (one["repository"] or "").startswith("https://"):
            component["externalReferences"] = [{"type": "vcs", "url": one["repository"]}]
        components.append(component)
        folders[reference(identity)] = pathlib.Path(one["manifest_path"]).parent
        if one["name"] == BUILT_IN:
            # 300.5.4+3.5.4: its own version, then that of the library.
            number = one["version"].split("+")[1]
            library = f"pkg:generic/openssl@{number}"
            components.append({"type": "library", "bom-ref": library, "purl": library, "name": "OpenSSL",
                               "version": number, "scope": "required", "licenses": licences("Apache-2.0"),
                               "externalReferences": [{"type": "website", "url": "https://openssl-library.org"}]})
            dependencies[reference(identity)] = [library]
            dependencies[library] = []
            folders[library] = pathlib.Path(one["manifest_path"]).parent / "openssl"
    if package == "midas-server":
        # Embedded into the reports the server writes.
        fonts = ROOT / "server/assets/fonts"
        font = "pkg:github/notofonts/latin-greek-cyrillic"
        together = hashlib.sha256(b"".join(path.read_bytes() for path in sorted(fonts.glob("*.ttf")))).hexdigest()
        components.append({"type": "library", "bom-ref": font, "purl": font, "name": "Noto Sans",
                           "version": together[:12], "scope": "required", "licenses": licences("OFL-1.1"),
                           "externalReferences": [{"type": "vcs", "url": "https://github.com/notofonts/latin-greek-cyrillic"}]})
        dependencies[None].append(font)
        dependencies[font] = []
        folders[font] = fonts
    return document(package, components, dependencies), folders


def panel():
    """What the browser gets. The rest of the lock file only builds it."""
    lock = (ROOT / "pnpm-lock.yaml").read_text(encoding="utf-8")
    integrity = {name: hash_ for name, hash_ in re.findall(
        r"^  '?((?:@[^@/\s]+/)?[^@'\s]+@[^:'\s(]+)'?:\n    resolution: \{integrity: sha512-([^}]+)\}", lock, re.M)}
    components, dependencies, folders = {}, {}, {}

    def visit(parent, folder, names):
        for name in names:
            place = next((base / "node_modules" / name for base in [folder, *folder.parents]
                          if (base / "node_modules" / name / "package.json").is_file()), None)
            if place is None:
                raise SystemExit(f"{name} is not installed; run pnpm install first")
            place = place.resolve()
            about = json.loads((place / "package.json").read_text(encoding="utf-8"))
            key = f"{about['name']}@{about['version']}"
            reference = "pkg:npm/" + key.replace("@", "%40", 1) if key.startswith("@") else f"pkg:npm/{key}"
            dependencies.setdefault(parent, []).append(reference)
            if reference in components:
                continue
            digest = base64.b64decode(integrity[key]).hex()
            components[reference] = {
                "type": "library", "bom-ref": reference, "purl": reference, "name": about["name"],
                "version": about["version"], "scope": "required", "licenses": licences(about.get("license")),
                "hashes": [{"alg": "SHA-512", "content": digest}]}
            folders[reference] = place
            dependencies.setdefault(reference, [])
            visit(reference, place, about.get("dependencies", {}))

    manifest = json.loads((ROOT / "web-panel/package.json").read_text(encoding="utf-8"))
    visit(None, ROOT / "web-panel", manifest["dependencies"])
    return document("web-panel", components.values(), dependencies), folders


def bundled():
    """PostgreSQL, the relay and the runtime, as the build of the Windows setup pins them."""
    source = (ROOT / ".github/scripts/build-windows-setup.py").read_text(encoding="utf-8")
    current = re.search(r'"current": \{(.*?)\n?    \}', source, re.S).group(1)
    pins = {name: (number, digest) for name, number, digest in re.findall(r'"(\w+)": \("([^"]+)", "([0-9a-f]{64})"\)', current)}
    about = {
        "postgres": ("PostgreSQL", "PostgreSQL", "https://www.postgresql.org", "pkg:generic/postgresql@{}"),
        "relay": ("eturnal", "Apache-2.0", "https://eturnal.net", "pkg:github/processone/eturnal@{}"),
    }
    if set(pins) != set(about):
        raise SystemExit(f"the setup bundles something else now: {sorted(pins)}")
    components, dependencies = [], {None: []}
    for name, (title, licence, site, purl) in about.items():
        number, digest = pins[name]
        reference = purl.format(number)
        components.append({"type": "application", "bom-ref": reference, "purl": reference, "name": title,
                           "version": number, "scope": "required", "licenses": licences(licence),
                           "hashes": [{"alg": "SHA-256", "content": digest}],
                           "externalReferences": [{"type": "website", "url": site}]})
        dependencies[None].append(reference)
        dependencies[reference] = []
    runtime = "pkg:generic/microsoft-visual-cpp-redistributable"
    components.append({"type": "library", "bom-ref": runtime, "name": "Microsoft Visual C++ Redistributable",
                       "version": "14", "scope": "required",
                       "licenses": [{"license": {"name": "Microsoft Software License Terms"}}],
                       "description": "The version comes from the build machine and is checked for Microsoft's signature."})
    dependencies[None].append(runtime)
    dependencies[runtime] = []
    return document("midas-server-setup", components, dependencies), {}


def texts(folder):
    return sorted(path for path in folder.iterdir() if path.is_file() and LICENCE.match(path.name))


def notices(products, output):
    """Every licence text once, with everything it is for."""
    used, places = {}, {}
    for listed, folders in products:
        used.update({one["bom-ref"]: one for one in listed["components"] if one.get("scope") == "required"})
        places.update(folders)
    found, without = collections.defaultdict(list), []
    for reference, component in sorted(used.items()):
        if reference not in places or "purl" not in component:
            continue
        title = f"{component['name']} {component['version']} ({component['licenses'][0]['expression']})"
        own = texts(places[reference])
        if not own:
            links = [link["url"] for link in component.get("externalReferences", [])]
            without.append((title, links[0] if links else ""))
        for path in own:
            found[path.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()].append(title)
    parts = ["Third-party software in MIDAS\n\nMIDAS itself is under the GNU Affero General Public License, version 3."]
    if without:
        for title, _ in without:
            # A choice needs the text of one of them.
            choice = [name for name in re.findall(r"[A-Za-z0-9.-]+", title.split("(")[1]) if name in STANDARD]
            if any(STANDARD[name] in text for name in choice for text in found):
                continue
            kept = next((path for name in choice if (path := LICENCES / f"{name}.txt").is_file()), None)
            if kept is None:
                raise SystemExit(f"no text at all for {title}")
            found[kept.read_text(encoding="utf-8").replace("\r\n", "\n").strip()].append(kept.stem)
        parts.append("These packages name their licence but come without a text of their own. The standard texts are "
                     "below, and their source is in the source package of the release as well:\n\n"
                     + "\n".join(f"  {title}  {link}" for title, link in without))
    for text, titles in sorted(found.items(), key=lambda item: item[1]):
        parts.append("\n".join(f"  {one}" for one in sorted(set(titles))) + "\n\n" + text)
    output.write_text(("\n\n" + "=" * 100 + "\n\n").join(parts) + "\n", encoding="utf-8", newline="\n")
    print(f"{output}: {len(used)} packages, {len(found)} texts, {len(without)} without a text of their own")


if __name__ == "__main__":
    arguments = argparse.ArgumentParser()
    commands = arguments.add_subparsers(dest="command", required=True)
    for name in ("rust", "panel", "bundled", "notices"):
        command = commands.add_parser(name)
        command.add_argument("--output", type=pathlib.Path, required=True)
        if name == "rust":
            command.add_argument("--package", required=True)
            command.add_argument("--target", required=True)
        if name == "notices":
            command.add_argument("--panel", action="store_true")
            command.add_argument("products", nargs="+")
    options = arguments.parse_args()
    options.output.parent.mkdir(parents=True, exist_ok=True)
    if options.command == "notices":
        notices([rust(*product.split("=")) for product in options.products] + ([panel()] if options.panel else []),
                options.output)
    else:
        found, _ = {"rust": lambda: rust(options.package, options.target), "panel": panel,
                         "bundled": bundled}[options.command]()
        options.output.write_text(json.dumps(found, indent=1) + "\n", encoding="utf-8", newline="\n")
        shipped = sum(one["scope"] == "required" for one in found["components"])
        print(f"{options.output}: {shipped} in the product, {len(found['components']) - shipped} only in its build")
