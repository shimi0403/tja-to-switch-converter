# tja-to-switch-converter

**日本語** | [English](README.md)

TJA譜面を、Nintendo Switch版『太鼓の達人 ドンダフルフェスティバル』用のRomFSデータ（`atmosphere/contents/<TitleID>/romfs/Data/StreamingAssets/Cache/`）へ直接変換するツールです。

## 対応バージョン

JP v6.2.0 / JP v7.0.0 / US v7.0.0 / ASIA v6.2.0。GUIの「バージョン」で選択してください。

## 前提条件（Switch側）

Switch本体に [shimix-taiko-patch](https://github.com/shimi0403/shimix-taiko-patch) **v1.2.0以上**（`romfs_cache` + 楽曲スロット拡張）が適用されている必要があります。曲バンドルは `romfs/Data/StreamingAssets/Cache/` へ直接出力されるため、`SDCache` の4GB分割やJKSV / DBIによるCache Storageへのインポートは不要です。

## 使い方

1. Switch版の `readassets` フォルダ（`musicdata.unity3d` を含む）を用意します。
2. `tja-to-switch-gui.exe` を起動し、フォルダや譜面を選択して変換します。
3. 出力された `atmosphere/contents` フォルダをSDカードへコピーします（またはGUIの「SDカード同期先」を指定します）。

## 必要なもの

- Windows 10 / 11
- `tja2fumen.dll`（`tja-to-switch-gui.exe` / `Bridge.exe` と同じフォルダに配置。`RF.TekaTeka.dll`、`SonicAudioLib.dll`、`BepInEx`、Steam版ゲーム本体は**不要**です）
- Switch版の `readassets` フォルダ（`musicdata.unity3d` を含むもの）

## 必要なファイルと配置場所

### `tja2fumen.dll`

`tja-to-switch-gui.exe` / `Bridge.exe` の隣に `tja2fumen.dll` を配置してください（または環境変数 `TJA2FUMEN_DLL` でパスを指定します）。`tja2fumen.dll` は [tja2fumen](https://github.com/TekaTeka/tja2fumen) / [TekaTeka-kosoku](https://gitea.tendokyu.moe/shimi/TekaTeka-kosoku) から入手できます。

### Switch版 readassets（ベースアセット）

次のどちらかに配置してください。

- `tja-to-switch-gui.exe` の隣に、GUIで選択中のバージョン名のフォルダとして配置します。`switch_base_readassets\`（JP v6.2.0。自動検出されます）、`switch_base_readassets_jp7\`（JP v7.0.0）、`switch_base_readassets_us7\`（US v7.0.0）、`switch_base_readassets_asia62\`（ASIA v6.2.0）。いずれも `musicdata.unity3d` を含むフォルダです。
- 任意の場所に置き、GUIの「ベースアセット」欄でフォルダを指定します。

## 免責事項

個人利用・研究目的で提供されています。導入やデータ改変で生じたいかなる問題についても作者は責任を負いません。オンラインマルチプレイでの改変データ利用は行わないでください。
