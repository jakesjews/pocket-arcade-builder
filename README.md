# Pocket Arcade Builder

Build verified arcade images for **bazset** and **EmDav** cores on an Analogue Pocket. Run the same plugin in [pupdate](https://github.com/mattpannella/pupdate) or [Pocket Sync](https://github.com/neil-morrison44/pocket-sync).

Start with **Audit only**. Some Sega System 1/2, Sega System E and Irem M62 images can be built from files already on the card. For other games, supply your own MAME sets or finished images. The plugin runs offline and includes no games, BIOS files, keys or FPGA cores.

[Supported games, versions and input files](GAMES.md) · [Latest release](https://github.com/jakesjews/pocket-arcade-builder/releases/latest)

## Install

First install the cores you want with your usual updater. Choose either host.

**pupdate** — From the root of the card on macOS or Linux, run the following commands. On Windows use `pupdate.exe` in place of `./pupdate`.

```sh
./pupdate plugins -i jakesjews/pocket-arcade-builder
./pupdate plugins -r jakesjews/pocket-arcade-builder
```

If running from another directory, add `-p /absolute/path/to/card` to both commands. You can also install by repository URL in the Plugins menu.

**Pocket Sync** — Open **Plugins → Add**, paste the repository URL below, then run **Pocket Arcade Builder**. Add the plugin separately in each app you use.

```text
https://github.com/jakesjews/pocket-arcade-builder
```

## Build games

1. Choose **Audit only**. It checks installed core IDs, versions, platform IDs, existing images and available inputs. It tries conversions in memory and writes nothing.
2. Look up the game in [GAMES.md](GAMES.md). Create `Assets/arcade-import/` on the SD card and place inputs directly inside it. Leave individual MAME ZIPs intact. Include parent sets for split releases and any required BIOS or device files. The plugin matches chips by CRC32, so filenames can vary.
3. Run **Install missing images only**. This leaves every existing file in place. The plugin writes verified images to the paths expected by the installed launchers.
4. If an existing file has the wrong format, review **Repair available** in the audit. **Install and repair** acts on **all** supported installed games with valid inputs. It first copies each conflicting original to `Backups/PocketArcade/<path under Assets>.<original SHA-256>.bak` and checks that copy. Files without a verified replacement are left alone.

For example, put `fantzn2.zip` in `Assets/arcade-import/` for bazset Sega System E. The output goes to `Assets/segasysteme/bazset.SegaSystemE/roms/fantzn2.rom`. For EmDav Street Fighter EX (USA), supply `sfexu.zip`, its parent `sfex.zip`, `coh1000c.zip` and `dl-1425.bin`. One verified build can serve both the ZN-1 collection and its standalone launcher.

**Input formats** include stored or Deflate ZIPs up to 1 GiB, loose chips and complete `.rom` images up to 192 MiB each. Subfolders, nested ZIPs and 7z archives are skipped. Some PGM games also need the full [EmDav-PGM-Pocket-2026-12-08.zip](https://github.com/emdavfpga-code/openFPGA-PolyGameMaster/releases/tag/v2026.12.08) for patch metadata. Leave that release ZIP intact too.

Keep other updaters closed while writing. If a bulk update restores an incompatible image, turn off automatic asset downloads for that specific core or exclude it from the bulk operation and run the audit again. The plugin leaves updater settings, other cores, saves and menus alone.

## Optional automation

For pupdate **Update All**, put the single word `missing` in `Assets/arcade-import/auto.txt`, then run the first command below. Use the second command to turn off the hook.

```sh
./pupdate plugins --set-auto jakesjews/pocket-arcade-builder --phase after
./pupdate plugins --unset-auto jakesjews/pocket-arcade-builder
```

The mode file affects **both hosts**, including manual runs. It also accepts `audit` or `repair`. Only choose `repair` if you want unattended replacements with backups. Remove `auto.txt` to restore the menu.

### Copy or download from a personal collection

The optional [staging helper](tools/stage.py) runs on your computer from the source checkout with Python 3.9+ and curl for HTTPS. Point it at a flat directory or HTTPS base URL you control. It previews candidate files for an installed core. Add `--apply` to transfer them, then run the plugin. You can replace `--core <id>` with `--all` to include every supported installed core.

```sh
python3 tools/stage.py /Volumes/Untitled /path/to/mame --core EmDav.CapcomZN1
python3 tools/stage.py /Volumes/Untitled /path/to/mame --core EmDav.CapcomZN1 --apply
```

It uses the names from GAMES.md, skips matching installed images and existing input filenames, and checks for relevant chip CRCs. It can request extra parent sets for merged collections. A missing file is reported and the remaining transfers continue. Only the plugin verifies the assembled image. No download site or credentials are configured.

## Coverage and limits

The first release covers **56 core IDs** (32 bazset and 24 EmDav), **319 chip recipes** and **334 image paths** including alternate launchers and a finished-image import for [B.Rap Boys](https://github.com/bazset/OpenFPGA_BAZSET/tree/49ff8e2f36522063e681645150bbfa45ba942f42/B_Rap_Boys/tools/rom_builder). EmDav coverage includes Capcom ZN-1, SSV and PGM. Unsupported releases and shared NBA Jam, Smash TV and Trog destinations are skipped.

The two updaters do not turn loose MRAs on the card into these downloads. This plugin embeds recipes derived from MRA definitions and upstream packers, handles custom layouts and writes the final `.rom` files directly. Every output must match its published SHA-256 before installation. Working filenames alone can be misleading.

The release was exercised with pupdate 5.12.0 against an isolated card layout and with the Extism 1.41.0 interface used by Pocket Sync. Tests included 47 on-card conversions and 36 outputs assembled from repacked chip inputs. Those tests overlap. Many recipes still need real input sets and hardware testing. Please report the core ID, version, game and log excerpt in [Issues](https://github.com/jakesjews/pocket-arcade-builder/issues). Leave game data out of reports.

If a write is interrupted, inspect any `.rom.arcade-part` file and the backup before retrying. The plugin refuses to overwrite a leftover temporary file. To restore a backup, close the updaters, save the replacement elsewhere, then copy the backup to its original path under `Assets/` without the hash and `.bak` suffix.

## Build from source

Use stable Rust with rustfmt and Clippy. The pinned [recipe table](data/games.json) ships in the repository, so normal builds require no upstream core releases.

```sh
rustup target add wasm32-wasip1
python3 -m unittest tools.test_stage
./tools/release.sh
```

The script tests the Rust code, runs Clippy, builds the WASM module and places release files in `dist/`. To regenerate the table, run `python3 tools/catalog.py` with curl available. This fetches the pinned upstream files into `target/upstream/`, reads their metadata and updates GAMES.md and data/. Review the diff and verify new target paths against the released core and instance JSON before publishing. Attach `plugin.wasm` and `plugin.json` separately to a stable GitHub release alongside checksums and notices.

GPL-3.0-or-later. See [LICENSE](LICENSE), [upstream credits](NOTICES.md) and [dependency notices](THIRD_PARTY_NOTICES.txt).
