"""Stage missing inputs from a personal collection. Use --apply to copy or download."""

import argparse
import hashlib
import json
import shutil
import subprocess
import sys
import tempfile
import zipfile
import zlib
from pathlib import Path
from urllib.parse import quote, urlsplit

CATALOG = Path(__file__).resolve().parents[1] / "data" / "games.json"
LIMIT = 1 << 30


def verified(path, expected):
    if not path.is_file():
        return False
    with path.open("rb") as file:
        digest = hashlib.sha256()
        for chunk in iter(lambda: file.read(1024 * 1024), b""):
            digest.update(chunk)
        return digest.hexdigest() == expected


def plan(root, core):
    games = json.loads(CATALOG.read_text())
    cores = {}
    archives = {}
    for game in games:
        if not game.get("parts"):
            continue
        for target in game["targets"]:
            name = target["core"]
            if core and name != core:
                continue
            if name not in cores:
                path = root / "Cores" / name / "core.json"
                if not path.is_file():
                    cores[name] = False
                    continue
                meta = json.loads(path.read_text(encoding="utf-8-sig"))["core"][
                    "metadata"
                ]
                cores[name] = (
                    meta["version"] == target["version"]
                    and meta["platform_ids"][0] == target["path"].split("/")[0]
                )
            if cores[name] and not verified(
                root / "Assets" / target["path"], game["sha"]
            ):
                crcs = {
                    chip["crc"]
                    for part in game["parts"]
                    for chip in part.get("lanes", [part])
                    if "crc" in chip
                }
                for archive in game["archives"]:
                    if (
                        not archive
                        or Path(archive).name != archive
                        or archive.startswith(".")
                    ):
                        raise ValueError(f"Invalid archive name {archive!r}")
                    archives.setdefault(archive, set()).update(crcs)
                break
    if not any(cores.values()):
        raise ValueError(
            "No matching installed core with a supported version and platform"
        )
    return archives


def stage(source, dest, wanted):
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest.parent) as scratch:
        part = Path(scratch) / "input"
        if source.startswith("https://"):
            url = source.rstrip("/") + "/" + quote(dest.name, safe="")
            subprocess.run(
                [
                    "curl",
                    "-q",
                    "-fsSL",
                    "--proto",
                    "=https",
                    "--max-filesize",
                    str(LIMIT),
                    "--connect-timeout",
                    "20",
                    "--max-time",
                    "600",
                    "-o",
                    str(part),
                    url,
                ],
                check=True,
            )
        else:
            src = Path(source) / dest.name
            if not src.is_file() or src.stat().st_size > LIMIT:
                raise ValueError("missing or larger than 1 GiB")
            shutil.copyfile(src, part)
        if dest.suffix.lower() == ".zip":
            with zipfile.ZipFile(part) as archive:
                if not any(member.CRC in wanted for member in archive.infolist()):
                    raise ValueError("no matching chip CRCs")
        elif (
            part.stat().st_size > 192 * 1024 * 1024
            or zlib.crc32(part.read_bytes()) not in wanted
        ):
            raise ValueError("unexpected chip CRC")
        # Exclusive creation also protects existing inputs on case-insensitive cards.
        with part.open("rb") as src, dest.open("xb") as out:
            try:
                shutil.copyfileobj(src, out)
                out.flush()
            except OSError:
                dest.unlink()
                raise


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("card", type=Path)
    parser.add_argument(
        "source", help="Directory or HTTPS base URL with flat, named sets"
    )
    selection = parser.add_mutually_exclusive_group(required=True)
    selection.add_argument("--core", help="Exact core ID from GAMES.md")
    selection.add_argument(
        "--all", action="store_true", help="All supported installed cores"
    )
    parser.add_argument(
        "--apply", action="store_true", help="Transfer the listed inputs"
    )
    args = parser.parse_args()
    if "://" in args.source:
        url = urlsplit(args.source)
        if (
            not args.source.startswith("https://")
            or not url.hostname
            or url.username is not None
            or url.query
            or url.fragment
        ):
            parser.error("Use an HTTPS base URL without credentials, query or fragment")
    elif not Path(args.source).is_dir():
        parser.error("Source directory does not exist")
    folder = args.card / "Assets" / "arcade-import"
    if folder.is_symlink() or folder.parent.is_symlink():
        parser.error("Refusing symlinked destination")
    try:
        archives = plan(args.card, args.core)
    except (ValueError, OSError, KeyError, IndexError) as exc:
        parser.error(str(exc))
    failed = 0
    for name, wanted in sorted(archives.items()):
        dest = folder / name
        if dest.exists() or dest.is_symlink():
            continue
        print(name, flush=True)
        if args.apply:
            try:
                stage(args.source, dest, wanted)
            except (
                OSError,
                ValueError,
                zipfile.BadZipFile,
                subprocess.CalledProcessError,
            ) as exc:
                print(f"{name}: {exc}", file=sys.stderr)
                failed += 1
    print(
        f"{failed} failed"
        if args.apply
        else "Preview only. Use --apply to stage inputs."
    )
    return int(failed > 0)


if __name__ == "__main__":
    sys.exit(main())
