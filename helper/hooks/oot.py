"""Ocarina of Time: its own client, and pallago's patcher for its .apz5."""

import os
import tempfile
import zipfile

from hooks import PlayError, run_client


def patch(game: str, patch_file: str, rom_bytes: bytes, output: str) -> None:
    """Patches Ocarina of Time with Archipelago's own patch code. Archipelago registers no patch handler for its .apz5."""
    import n64_decompress
    from worlds.oot.N64Patch import apply_patch_file
    from worlds.oot.Rom import Rom
    try:
        data = n64_decompress.decompress(rom_bytes)
    except ValueError as e:
        raise PlayError(f"That ROM isn't the version {game} needs.") from e
    with zipfile.ZipFile(patch_file) as z:
        members = [n for n in z.namelist() if n.endswith(".zpf")]
    if not members:
        raise PlayError(f"This patch file doesn't hold a {game} patch.")
    # shortcut: the patched ROM stays decompressed (64 MiB); Archipelago recompresses with a native x86_64-only program. Upgrade if a core refuses it.
    with tempfile.TemporaryDirectory(prefix="pallago-oot-") as tmp:
        base = os.path.join(tmp, "base.z64")
        with open(base, "wb") as f:
            f.write(data)
        # force_use: read exactly this file, not Archipelago's cached ZOOTDEC.z64 (the size is already 64 MiB, so no decompression).
        rom = Rom(base, force_use=True)
        apply_patch_file(rom, patch_file, sub_file=members[0])
        os.makedirs(os.path.dirname(output) or ".", exist_ok=True)
        try:
            rom.write_to_file(output + ".tmp")
            os.replace(output + ".tmp", output)
        finally:
            if os.path.exists(output + ".tmp"):
                os.remove(output + ".tmp")


def start(argv: list[str], rom: str) -> None:
    run_client(argv, "OoTClient", "OoTClient", "OoTContext", "n64")
