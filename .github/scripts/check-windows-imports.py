"""Whether Windows programs of ours still start on the oldest Windows they are meant for.

    check-windows-imports.py <list> <program>...            fails for a function the list lacks
    check-windows-imports.py --write <list> <program>...    adds what is missing, to be looked up

Windows refuses to start a program that imports a function it does not have. The list names every
imported function after somebody looked up since when it exists; a newer one has to be found at
run time instead. Delay-loaded functions are listed too, because calling a missing one ends the
program.
"""

import pathlib
import struct
import sys


def imports(file):
    data = file.read_bytes()
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    assert data[pe:pe + 4] == b"PE\0\0", f"{file} is not a program"
    sections, optional_size = struct.unpack_from("<H", data, pe + 6)[0], struct.unpack_from("<H", data, pe + 20)[0]
    optional = pe + 24
    assert struct.unpack_from("<H", data, optional)[0] == 0x20B, f"{file} is not for 64 bits"
    table = optional + optional_size
    areas = [struct.unpack_from("<IIII", data, table + 40 * at + 8) for at in range(sections)]

    def place(address):
        for size, start, raw_size, raw in areas:
            if start <= address < start + max(size, raw_size):
                return raw + address - start
        raise ValueError(f"address {address:#x} is in no section")

    def text(address):
        start = place(address)
        return data[start:data.index(b"\0", start)].decode("ascii")

    def names(address):
        at = place(address)
        while entry := struct.unpack_from("<Q", data, at)[0]:
            yield f"#{entry & 0xFFFF}" if entry >> 63 else text((entry & 0x7FFFFFFF) + 2)
            at += 8

    # The import directory is entry 1, the one of delay-loaded libraries entry 13.
    for directory, step, name_at, table_at in [(1, 20, 12, 0), (13, 32, 4, 16)]:
        address = struct.unpack_from("<I", data, optional + 112 + 8 * directory)[0]
        if not address:
            continue
        at = place(address)
        while library := struct.unpack_from("<I", data, at + name_at)[0]:
            lookup = struct.unpack_from("<I", data, at + table_at)[0] or struct.unpack_from("<I", data, at + 16)[0]
            for function in names(lookup):
                yield f"{text(library).lower()} {function}"
            at += step


arguments = sys.argv[1:]
write = arguments[:1] == ["--write"]
listing, *programs = map(pathlib.Path, arguments[write:])
assert programs, __doc__
known = set(listing.read_text(encoding="utf-8").splitlines()) if listing.exists() else set()
found = {entry for program in programs for entry in imports(program)}
missing = sorted(found - known)
if write:
    listing.write_text("".join(f"{entry}\n" for entry in sorted(known | found)), encoding="utf-8", newline="\n")
print(f"{len(found)} imported functions in {len(programs)} programs, {len(missing)} not on the list")
if missing and not write:
    raise SystemExit("Look up since when Windows has these, then add them or load them at run time:\n" + "\n".join(missing))
