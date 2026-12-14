# tja-to-switch-converter

[日本語](README.ja.md) | **English**

Converts TJA charts directly into Switch RomFS data (`atmosphere/contents/<TitleID>/romfs/Data/StreamingAssets/Cache/`) for *Taiko no Tatsujin: Rhythm Festival*.

## Requirements

- Windows 10/11
- [shimix-taiko-patch](https://github.com/shimi0403/shimix-taiko-patch) **v1.2.0+** installed on Switch (`romfs_cache`)
- `tja2fumen.dll` next to `tja-to-switch-gui.exe` (included in releases; also available via [TekaTeka-kosoku](https://gitea.tendokyu.moe/shimi/TekaTeka-kosoku) or `TJA2FUMEN_DLL`). Steam, `BepInEx`, `RF.TekaTeka.dll`, and `SonicAudioLib.dll` are not required.
- Switch `readassets` folder containing `musicdata.unity3d` ([TekaTeka-kosoku](https://gitea.tendokyu.moe/shimi/TekaTeka-kosoku))

## Supported Versions

Place `readassets` in the corresponding folder next to `tja-to-switch-gui.exe` (or pick any folder in the GUI):

- **JP v6.2.0**: `switch_base_readassets\`
- **JP v7.0.0**: `switch_base_readassets_jp7\`
- **US v7.0.0**: `switch_base_readassets_us7\`
- **ASIA v6.2.0**: `switch_base_readassets_asia62\`

## Usage

1. **Prepare your Switch (first time only)**
   - Install [shimix-taiko-patch](https://github.com/shimi0403/shimix-taiko-patch) (**v1.2.0+**) onto your Switch SD card.
2. **Extract the tool**
   - Download the latest release zip (`tja-to-switch-v1.2.0-win-x64.zip`) from [Releases](https://github.com/shimi0403/tja-to-switch-converter/releases) and extract it to any folder.
   - Verify `tja-to-switch-gui.exe`, `Bridge.exe`, and `tja2fumen.dll` are in the same folder.
3. **Place base assets (`readassets`)**
   - Download the Switch `readassets` folder (containing `musicdata.unity3d`) matching your game region/version from [TekaTeka-kosoku](https://gitea.tendokyu.moe/shimi/TekaTeka-kosoku) and place it next to `tja-to-switch-gui.exe` using the folder name listed in **Supported Versions** above (e.g., `switch_base_readassets_jp7` for JP v7.0.0), or pick another folder via **Base Assets** in the GUI.
4. **Convert TJA charts in the GUI**
   1. Double-click `tja-to-switch-gui.exe`.
   2. Set **TJA Songs Folder** to the folder containing your `.tja` charts and audio files (`.ogg` / `.wav` / `.mp3`).
   3. Set **Title ID** and **Version** to match your Switch game (e.g., `0100BCA0135A0000 (JP)` + `JP7`).
   4. Check the songs you want to convert (when adding more songs later, click **Select Unconverted** to select only new charts; optionally check **Skip Preview Audio (Fast)** for quicker conversion).
   5. Click **Convert** and wait until the log prints `=== Conversion completed successfully ===`.
5. **Copy to your Switch SD card**
   - Click **Open Output** and copy the generated `atmosphere` folder directly to the root of your Switch SD card (merge/overwrite). Alternatively, set **SD Sync Drive (Opt)** before converting to sync automatically.
   - Launch the game on your Switch — no `SDCache` splitting or JKSV/DBI Cache Storage import is needed.

## Disclaimer

For personal/research use only. Use at your own risk; do not use modified data online.
