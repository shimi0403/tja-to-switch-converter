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

## Disclaimer

For personal/research use only. The author is not responsible for any damage caused by use or modification. Never use modified data in online multiplayer.
