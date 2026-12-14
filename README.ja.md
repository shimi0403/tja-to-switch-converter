# tja-to-switch-converter

**日本語** | [English](README.md)

TJA譜面をNintendo Switch版『太鼓の達人 ドンダフルフェスティバル』用のRomFSデータ（`atmosphere/contents/<TitleID>/romfs/Data/StreamingAssets/Cache/`）へ直接変換するツールです。

## 必要なもの

- Windows 10 / 11
- Switch本体への [shimix-taiko-patch](https://github.com/shimi0403/shimix-taiko-patch) **v1.2.0以上**（`romfs_cache`）の導入
- `tja2fumen.dll`（リリースzipに同梱。`tja-to-switch-gui.exe` と同じフォルダに配置、または環境変数 `TJA2FUMEN_DLL` で指定。[tja2fumen](https://github.com/TekaTeka/tja2fumen) / [TekaTeka-kosoku](https://gitea.tendokyu.moe/shimi/TekaTeka-kosoku) からも入手可）。Steam版ゲーム、`BepInEx`、`RF.TekaTeka.dll`、`SonicAudioLib.dll` は不要です。
- Switch版の `readassets` フォルダ（`musicdata.unity3d` を含むもの。[TekaTeka-kosoku](https://gitea.tendokyu.moe/shimi/TekaTeka-kosoku)）

## 対応バージョンとベースアセット配置

`tja-to-switch-gui.exe` と同じ場所に以下のフォルダ名で配置するか、GUIの「ベースアセット」で任意のフォルダを指定してください。

- **JP v6.2.0**: `switch_base_readassets\`
- **JP v7.0.0**: `switch_base_readassets_jp7\`
- **US v7.0.0**: `switch_base_readassets_us7\`
- **ASIA v6.2.0**: `switch_base_readassets_asia62\`

## 使い方

1. `tja-to-switch-gui.exe` を起動し、譜面とバージョンを選んで変換します。
2. 出力された `atmosphere/contents` をSDカードへコピーします（GUIのSDカード同期も利用可）。`SDCache` 分割やJKSV / DBIインポートは不要です。

## 免責事項

個人利用・研究目的限定です。利用は自己責任で行い、オンラインでは使用しないでください。
