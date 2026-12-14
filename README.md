# tja-to-switch-converter

[日本語](README.ja.md) | **English**

Converts TJA charts directly into Switch RomFS data (`atmosphere/contents/<TitleID>/romfs/Data/StreamingAssets/Cache/`) for *Taiko no Tatsujin: Rhythm Festival*.

## Requirements

- Windows 10/11
- [shimix-taiko-patch](https://github.com/shimi0403/shimix-taiko-patch) **v1.2.0+** installed on Switch (`romfs_cache`)
- `tja2fumen.dll` next to `tja-to-switch-gui.exe` (included in releases; also available via [tja2fumen](https://github.com/TekaTeka/tja2fumen) / [TekaTeka-kosoku](https://gitea.tendokyu.moe/shimi/TekaTeka-kosoku) or `TJA2FUMEN_DLL`). Steam, `BepInEx`, `RF.TekaTeka.dll`, and `SonicAudioLib.dll` are not required.
- Switch `readassets` folder containing `musicdata.unity3d` ([TekaTeka-kosoku](https://gitea.tendokyu.moe/shimi/TekaTeka-kosoku))

## Supported Versions

Place `readassets` in the corresponding folder next to `tja-to-switch-gui.exe` (or pick any folder in the GUI):

- **JP v6.2.0**: `switch_base_readassets\`
- **JP v7.0.0**: `switch_base_readassets_jp7\`
- **US v7.0.0**: `switch_base_readassets_us7\`
- **ASIA v6.2.0**: `switch_base_readassets_asia62\`

## Usage

1. Run `tja-to-switch-gui.exe`, select your TJA songs and target version, and convert.
2. Copy `atmosphere/contents` to your Switch SD card (or use SD Sync in the GUI). No `SDCache` splitting or JKSV/DBI import is needed.

## Disclaimer

For personal/research use only. Use at your own risk; do not use modified data online.
