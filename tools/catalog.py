"""Compile pinned upstream metadata into the offline recipe table. No upstream code is executed."""

import ast
import base64
import hashlib
import json
import re
import subprocess
import sys
import urllib.parse
import xml.etree.ElementTree as ET
from pathlib import Path
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
CACHE = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "target" / "upstream"
REV = "49ff8e2f36522063e681645150bbfa45ba942f42"
BASE = f"https://raw.githubusercontent.com/bazset/OpenFPGA_BAZSET/{REV}/"
SEGA = "Sega_System_1_2/tools/rom_builder/"
SOURCES = {
    "pgm": (
        "PolyGameMaster/releases/download/v2026.12.08/EmDav-PGM-Pocket-2026-12-08.zip",
        "b5f3e23f6892a5aeb0ae0f01b7cfe807f0a2d010d18371182f7148b34efaeb0b",
    ),
    "ssv": (
        "SSV/releases/download/v0.2.2/EmDav-SSV-Pocket-v0.2.2.zip",
        "7f7224ec0fe0a1c2eeab14fd224a91609319269f37135aef51eb28939112d0cf",
    ),
    "zn1": (
        "Capcom-ZN1/releases/download/v0.3.0/EmDav-Capcom-ZN1-Pocket-v0.3.0.zip",
        "265df077b1c53d4117720f3a595c66efea8d7eef63cf3eb7e70a4afb11dedabf",
    ),
}


def source(name, url=None, sha=None):
    path = CACHE / name
    if not path.exists():
        path.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run(
            [
                "curl",
                "-fsSL",
                "--retry",
                "2",
                url or BASE + urllib.parse.quote(name),
                "-o",
                str(path),
            ],
            check=True,
        )
    raw = path.read_bytes()
    if sha and hashlib.sha256(raw).hexdigest() != sha:
        raise ValueError(f"Unexpected checksum for {name}")
    return raw


def literal(src, name):
    # Only read named data, never import a downloaded Python module.
    node = next(
        x
        for x in ast.parse(src).body
        if isinstance(x, ast.Assign) and x.targets[0].id == name
    )
    return ast.literal_eval(node.value)


def fill(n, val=0):
    return {"hex": f"{val:02x}", "repeat": n}


def part(e, external=None):
    if e.tag == "interleave":
        return {"lanes": [part(x, external) for x in e]}
    assert e.tag == "part"
    if "crc" in e.attrib:
        item = {"crc": int(e.attrib["crc"], 16)}
    else:
        raw = bytes.fromhex(e.text)
        if external and len(raw) > 32:
            # Large PGM inline patches stay in the user's upstream package.
            buf, crc = external
            seq = (
                e.text.replace("\n", "\r\n").encode()
                if b"\r\n" in buf
                else e.text.encode()
            )
            item = {
                "crc": crc,
                "offset": buf.index(seq),
                "length": len(seq),
                "ascii": True,
            }
        else:
            item = {"hex": raw.hex()}
    for k in ["offset", "length", "repeat"]:
        if k in e.attrib:
            item[k] = int(e.get(k), 0)
    if e.get("map"):
        item["map"] = e.get("map")
    return item


def chip(crc, **kw):
    return {"crc": int(crc, 16), **kw}


def target(core, version, path):
    _, _platform, folder, _rel = path.split("/", 3)
    assert folder in (core, "common") and path.startswith("Assets/")
    return {"core": core, "version": version, "path": path[7:]}


def galaxian(g, profiles):
    p = profiles[g["set"]]
    blocks = []
    for region in p["sizes"]:
        for entry in p["regions"][region]:
            for at, length, off in entry.get(
                "segments", [[entry["offset"], entry["length"], 0]]
            ):
                blocks.append(
                    chip(
                        entry["crc32"], offset=off, length=length, at=at, region=region
                    )
                )
    return {
        "parts": blocks,
        "galaxian": {
            k: p[k] for k in ["sizes", "controls", "board", "fill", "transform"]
        },
    }


def bazset():
    cat = json.loads(source("Pocket_Manager/catalogue.json"))["cores"]
    paths = json.loads((ROOT / "tools" / "bazset-inputs.json").read_text())
    variants = {}
    profiles = {}
    for path in paths:
        raw = source(path)
        if path.endswith(".mra"):
            root = ET.fromstring(raw)
            key = root.findtext("setname")
            name = root.findtext("name") if key in ("nprinceso", "sscandal") else key
            profiles[name + ".rom"] = root
        else:
            for v in json.loads(raw).get("variants", []):
                if v.get("recipe") and v.get("sha256"):
                    variants[v["sha256"]] = v
    geos = literal(source(SEGA + "pocket_geometry_policy.py"), "_POLICY")
    tables = literal(source(SEGA + "pocket_decrypt_policy.py"), "_POLICY")
    galaxies = {
        p["id"]: p
        for p in json.loads(source("Galaxian_Hardware/tools/p006_game_profiles.json"))[
            "profiles"
        ]
    }
    diamond = source("Diamond_Run/tools/diamrun_rom_builder.py").decode()
    upl = json.loads(
        source(
            "Pocket_Manager/upstream-source/UPL_Arcade_Collection/tools/rom_manifest.json"
        )
    )
    (ROOT / "data" / "mc8123.bin").write_bytes(
        source(
            "UPL_Arcade_Collection/tools/mc8123_table.bin",
            sha="a7f83099dd4253765f07d9a1d9582ed75b0897a4f1ecb78efaa1c74a1613c188",
        )
    )
    for c in cat:
        core = c["core_ids"][0]
        for g in c["games"]:
            path = g["output"]
            if core == "bazset.UPLArcade":
                path = path.replace("/common/", f"/{core}/")
            entry = {
                "targets": [target(core, c["version"], path)],
                "sha": g["sha256"],
                "size": g["size"],
                "archives": g["archives"],
            }
            if g["sha256"] in variants:
                v = variants[g["sha256"]]
                assert v["size"] == g["size"]
                entry["parts"] = [part(p) for p in ET.fromstring(v["recipe"])]
                if v.get("header"):
                    entry.update(prefix=v["header"], checksum=True)
                if core == "bazset.toki_bazset":
                    entry["toki"] = True
                if core in ["bazset.IremM62", "bazset.SegaSystemE"]:
                    entry["reuse"] = "body"
            elif core == "bazset.SegaSystem12":
                r = profiles[Path(path).name]
                key = r.findtext("setname")
                mode = bytearray.fromhex(
                    " ".join(p.text for p in r.findall("rom[@index='1']/part"))
                )
                if key in geos:
                    mode[0] &= 251
                switches = r.find("switches")
                dips = (
                    switches.get("default", "ff,ff")
                    if switches is not None
                    else "ff,ff"
                )
                prefix = (
                    b"S1" + mode.ljust(4, b"\0") + bytes.fromhex(dips.replace(",", " "))
                )
                assert len(prefix) == 8
                payload = r.find("rom[@index='0']")
                entry.update(
                    prefix=prefix.hex(),
                    parts=[part(p) for p in payload],
                    reuse="sega",
                    archives=sorted(
                        set(payload.get("zip").split("|") + [key + ".zip"])
                    ),
                )
                if key in tables:
                    _, _, _, sha, at, n, encoded = tables[key]
                    data = (
                        bytes(int(n))
                        if encoded == "ZERO"
                        else base64.b64decode(encoded)
                    )
                    assert hashlib.sha256(data).hexdigest() == sha
                    if encoded == "ZERO":
                        entry["patch"] = dict(at=8 + int(at), **fill(int(n)))
                    else:
                        entry["patch"] = {"at": 8 + int(at), "hex": data.hex()}
            elif core == "bazset.GalaxianHardware":
                entry.update(galaxian(g, galaxies))
            elif core == "bazset.UPLArcade":
                item = upl[g["set"]]
                parts = []
                sizes = {}
                for name, region in item["regions"].items():
                    if name in ("proms", "maincpu_prom"):
                        continue
                    sizes[name] = region["size"]
                    for load in region["loads"]:
                        for at, n, start in load["copies"]:
                            parts.append(
                                chip(
                                    load["crc"],
                                    region=name,
                                    at=at,
                                    length=n,
                                    offset=start,
                                )
                            )
                entry.update(parts=parts, upl={"sizes": sizes, "mode": item["mode"]})
            elif core in ("bazset.Gorf", "bazset.Wizard of Wor"):
                gorf = core == "bazset.Gorf"
                crcs = (
                    "5b348321 62d6de77 1d3bc9c9 70046e56 2d456eb5 f7e4e155 4e2bd9b9 fe7b863d"
                    if gorf
                    else "c1295786 9be93215 75e5a22e ef28eb84 16912c2b 35797f82 ce404305"
                )
                ops = [chip(x) for x in crcs.split()]
                if not gorf:
                    ops.append(fill(4096, 255))
                entry.update(
                    parts=ops + [chip("528d1c57")], speech="gorf" if gorf else "wow"
                )
            elif core == "bazset.DiamondRun":
                ops = []
                end = 0
                for at, n, crc in re.findall(
                    r'Chip\("[^"]+", (0x\w+), (0x\w+), "(\w+)"', diamond
                ):
                    pos = int(at, 0)
                    if pos > end:
                        ops.append(fill(pos - end, 255 if end else 0))
                    ops.append(chip(crc))
                    end = pos + int(n, 0)
                assert end == 0x58000
                entry.update(parts=ops + [fill(0xC000, 255)])
            # Other games can still import a complete image by its verified hash.
            yield entry


def emdav(name):
    suffix, sha = SOURCES[name]
    source(name + ".zip", "https://github.com/emdavfpga-code/openFPGA-" + suffix, sha)
    with ZipFile(CACHE / (name + ".zip")) as z:
        targets = {}
        for path in sorted(z.namelist()):
            if not path.startswith("Cores/") or not path.endswith("/core.json"):
                continue
            core = path.split("/")[1]
            meta = json.loads(z.read(path))["core"]["metadata"]
            platform = meta["platform_ids"][0]
            prefix = f"Assets/{platform}/{core}/"
            slots = json.loads(z.read(path.replace("core.json", "data.json")))["data"][
                "data_slots"
            ]
            for k in z.namelist():
                if k.startswith(prefix) and k.endswith(".json"):
                    slots += json.loads(z.read(k))["instance"]["data_slots"]
            for s in slots:
                file = s.get("filename", "")
                if file.endswith(".rom"):
                    t = target(
                        core, meta["version"], f"Assets/{platform}/common/{file}"
                    )
                    if t not in targets.setdefault(file, []):
                        targets[file].append(t)
        if name == "pgm":
            sums = {
                line.split()[1]: line.split()[0]
                for line in z.read("rom_builder/ROM-SHA256.txt").decode().splitlines()
                if line.strip()
            }
            for k in sorted(z.namelist()):
                if not k.endswith(".mra") or "/not_working/" in k:
                    continue
                buf = z.read(k)
                r = ET.fromstring(buf)
                key = r.findtext("setname")
                file = (
                    key + ("-tw" if key == "puzzli2" and ", TW)" in k else "") + ".rom"
                )
                payload = r.find("rom[@index='0']")
                ops = [part(e, (buf, z.getinfo(k).CRC)) for e in payload]
                archives = payload.get("zip").split("|")
                if any(op.get("ascii") for op in ops):
                    archives.append(Path(suffix).name)
                yield {
                    "targets": targets[file],
                    "sha": sums[file],
                    "archives": archives,
                    "parts": ops,
                }
        if name == "zn1":
            code = z.read("Tools/CapcomZN1/pack.py")
            sums = literal(code, "expected")
            for key, crcs in literal(code, "sets").items():
                seq = crcs.split()
                ops = [chip("50033af6"), chip(seq[0])] + [
                    chip(x) for x in seq[1 : 7 if key != "glpracr" else 4]
                ]
                if key == "glpracr":
                    ops.extend([fill(0xC00000), fill(0x40000, 255), fill(0x400000)])
                elif key == "ts2":
                    ops.extend(
                        [fill(0xA00000), chip(seq[7]), fill(0x20000, 255), chip(seq[8])]
                    )
                else:
                    ops.extend(chip(x) for x in seq[7:-1])
                ops.extend(
                    [chip("d6cf5ef5", length=8192), chip("bb7ba033"), chip(seq[-1])]
                )
                inputs = [key + ".zip", "coh1000c.zip", "dl-1425.bin"]
                if key == "sfexu":
                    inputs.append("sfex.zip")
                yield {
                    "targets": targets[key + ".rom"],
                    "sha": sums[key],
                    "size": 30679056,
                    "archives": inputs,
                    "parts": ops,
                }
        if name == "ssv":
            games = json.loads(z.read("Tools/SSV/ssv_sets.json"))["games"]
            for key, g in games.items():
                parts = []
                for ch in g["chips"]:
                    for x in ch["place"]:
                        parts.append(
                            chip(
                                ch["crc"],
                                at=x["at"],
                                step=x.get("step", 1),
                                gfx=x["kind"] == "graphics",
                            )
                        )
                yield {
                    "targets": targets[key + ".rom"],
                    "sha": g["imageSha256"],
                    "size": g["imageSize"],
                    "archives": [key + ".zip"]
                    + (
                        ["st010.zip"]
                        if any(c["name"] == "st010.bin" for c in g["chips"])
                        else []
                    ),
                    "parts": parts,
                    "ssv": g["quarterSize"],
                }


def main():
    games = list(bazset()) + [g for name in SOURCES for g in emdav(name)]
    paths = set()
    groups = {}
    for g in games:
        assert len(g["sha"]) == 64 and g["targets"]
        for t in g["targets"]:
            p = t["path"]
            assert (
                p not in paths
                and p.endswith(".rom")
                and ".." not in p
                and not p.startswith("/")
            )
            paths.add(p)
            groups.setdefault((t["core"], t["version"]), []).append(
                (p, g["archives"], bool(g.get("parts")))
            )
    print(
        len(games),
        "entries,",
        len(groups),
        "core IDs,",
        len(paths),
        "destinations,",
        sum(bool(g.get("parts")) for g in games),
        "chip recipes",
    )
    lines = [
        "# Game coverage",
        "",
        "The ZIP names are input hints. Use the release of each core shown here. Split sets can also require parent or device archives. Every output must match its pinned SHA-256. A full image can be supplied for any entry.",
        "",
        "| Core | Version | Destination under Assets | Inputs |",
        "|---|---|---|---|",
    ]
    for (core, version), entries in sorted(
        groups.items(), key=lambda x: x[0][0].lower()
    ):
        for p, names, has in sorted(entries):
            lines.append(
                f"| {core} | {version} | `{p}` | "
                + (", ".join(names) if has else "Finished image only")
                + " |"
            )
    (ROOT / "GAMES.md").write_text("\n".join(lines) + "\n")
    (ROOT / "data" / "games.json").write_text(
        "[\n"
        + ",\n".join(
            json.dumps(g, separators=(",", ":"), sort_keys=True) for g in games
        )
        + "\n]\n"
    )


if __name__ == "__main__":
    main()
