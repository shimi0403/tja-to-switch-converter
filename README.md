# tja-to-switch-converter

[日本語](README.ja.md) | **English**

Convert TJA charts into Nintendo Switch cache data (SDCache) for Taiko no Tatsujin: Rhythm Festival.

## Supported versions

JP v6.2.0 / JP v7.0.0 / US v7.0.0 / ASIA v6.2.0 — select the version in the GUI.

## How to use

1. Prepare the Steam game (with RF.TekaTeka) and a Switch `readassets` folder.
2. Launch `tja-to-switch-gui.exe`, set the folders, and convert.
3. Copy `atmosphere/contents` to the SD card and import `SDCache` into your save data (e.g. with JKSV).

## Requirements

- Windows 10/11
- RF.TekaTeka plugin DLLs (`BepInEx\plugins\RF.TekaTeka` in the release zip; the Steam game itself is not required)
- A Switch-version `readassets` folder (containing `musicdata.unity3d`)

## Required files and where to put them

Both the RF.TekaTeka plugin and the Switch `readassets` can be downloaded from [TekaTeka-kosoku](https://gitea.tendokyu.moe/shimi/TekaTeka-kosoku).

### RF.TekaTeka plugin DLLs

The release zip already includes them under `BepInEx\plugins\RF.TekaTeka\` — keep that folder as-is next to `tja-to-switch-gui.exe`. When building from source (or to update the plugin), place the DLLs (`RF.TekaTeka.dll`, `tja2fumen.dll`, `SonicAudioLib.dll`, and their dependencies) in:

```
<game root>\BepInEx\plugins\RF.TekaTeka\
```

The game root is auto-detected from that folder (a folder containing `BepInEx\plugins\RF.TekaTeka\RF.TekaTeka.dll`), or set it explicitly with the `GAME_ROOT` environment variable.

### Switch readassets (base assets)

Pick either placement:

- Next to `tja-to-switch-gui.exe`, in a folder named for the selected game version — `switch_base_readassets\` (JP v6.2.0, auto-detected), `switch_base_readassets_jp7\` (JP v7.0.0), `switch_base_readassets_us7\` (US v7.0.0), `switch_base_readassets_asia62\` (ASIA v6.2.0) — each containing `musicdata.unity3d`.
- Or anywhere else, selected in the GUI's base-assets field.

## Disclaimer

For personal/research use only. The author is not responsible for any damage caused by use or modification. Never use modified data in online multiplayer.
