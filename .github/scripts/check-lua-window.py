"""Exercise the Extended rules mod in a disposable profile with installed game data."""
import json
from pathlib import Path
import shutil
import os
import subprocess
import sys
import tempfile


def run(binary, root, name, mod, clicks):
    profile = root / name
    profile.mkdir()
    options = {"check_updates": False, "lua_enabled": [mod]}
    (profile / "options.json").write_text(json.dumps(options), encoding="utf-8")
    hand = []
    for i, (x, y) in enumerate(clicks):
        frame = 8 + i * 3
        hand += [f"{frame}:d:{x}:{y}", f"{frame+1}:u:{x}:{y}"]
    subprocess.run(
        [binary, "--headless", "--size", "1100x760", "--scenario", "US_East",
         "--year", "1830", "--ai", "2", "--user-dir", profile, "--window", "rules",
         "--frames", "30", "--hand", ",".join(hand), "--keys", "23:F9"],
        check=True, timeout=120, env=dict(os.environ, SMR_MODS_DIR=str(root / "mods")),
    )
    return json.loads((profile / "quick.json").read_text(encoding="utf-8"))


def main():
    binary = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        shutil.copytree(Path(__file__).resolve().parents[2] / "mods", root / "mods")
        for name, x in [("ok", 886), ("cancel", 954)]:
            # All engines, Right Now, add money, OK or Cancel, then F9.
            save = run(binary, root, name, "GameRules", [(581, 604), (525, 124), (776, 270), (x, 694)])
            assert save["rules"]["any_year"] == (name == "ok"), name
            assert save["players"][0]["cash"] == 1_500_000, name
            assert save["version"] == 2 and not save.get("mod_data"), name
        # Edit an unrelated interface without rebuilding. Enable longer years.
        script = root / "mods/LongWeekends/Lua/ui.lua"
        script.write_text(script.read_text(encoding="utf-8").replace("or config.slow", "or 6"), encoding="utf-8")
        save = run(binary, root, "changed", "LongWeekends", [(263, 295), (766, 534)])
        assert save["rules"]["year"] == 6
    print("Lua window checks passed")


if __name__ == "__main__":
    main()
