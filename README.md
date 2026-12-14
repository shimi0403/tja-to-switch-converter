# tja-to-switch-converter

[日本語](README.ja.md) | **English**

Convert TJA charts directly into Nintendo Switch RomFS data (`atmosphere/contents/<TitleID>/romfs/Data/StreamingAssets/Cache/`) for Taiko no Tatsujin: Rhythm Festival.

## Supported versions

JP v6.2.0 / JP v7.0.0 / US v7.0.0 / ASIA v6.2.0 — select the version in the GUI.

## Prerequisite (Switch side)

Requires [shimix-taiko-patch](https://github.com/shimi0403/shimix-taiko-patch) **v1.2.0+** (`romfs_cache` + save slot expansion) installed on your Switch. Because song bundles are loaded directly from `romfs/Data/StreamingAssets/Cache/`, no `SDCache` splitting or JKSV/DBI Cache Storage import is needed.

## How to use

1. Place a Switch `readassets` folder (containing `musicdata.unity3d`) next to `tja-to-switch-gui.exe` (or select it in the GUI).
2. Launch `tja-to-switch-gui.exe`, select your TJA songs, and convert.
3. Copy `atmosphere/contents` from the output folder to your Switch SD card (or set the SD Sync Drive in the GUI).

## Requirements

- Windows 10/11
- `tja2fumen.dll` next to `tja-to-switch-gui.exe` and `Bridge.exe` (`RF.TekaTeka.dll`, `SonicAudioLib.dll`, `BepInEx`, and the Steam game are **not** required)
- A Switch-version `readassets` folder (containing `musicdata.unity3d`)

## Required files and where to put them

### `tja2fumen.dll`

Place `tja2fumen.dll` next to `tja-to-switch-gui.exe` / `Bridge.exe` (or set `TJA2FUMEN_DLL` to its path). It can be obtained from [tja2fumen](https://github.com/TekaTeka/tja2fumen) / [TekaTeka-kosoku](https://gitea.tendokyu.moe/shimi/TekaTeka-kosoku).

### Switch readassets (base assets)

Pick either placement:

- Next to `tja-to-switch-gui.exe`, in a folder named for the selected game version — `switch_base_readassets\` (JP v6.2.0, auto-detected), `switch_base_readassets_jp7\` (JP v7.0.0), `switch_base_readassets_us7\` (US v7.0.0), `switch_base_readassets_asia62\` (ASIA v6.2.0) — each containing `musicdata.unity3d`.
- Or anywhere else, selected in the GUI's base-assets field.

## Disclaimer

For personal/research use only. The author is not responsible for any damage caused by use or modification. Never use modified data in online multiplayer.
