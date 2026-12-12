# tja-to-switch-converter

**日本語** | [English](README.md)

TJA譜面を、Nintendo Switch版『太鼓の達人 ドンダフルフェスティバル』用キャッシュ（SDCache）に変換するツールです。

## 対応バージョン

JP v6.2.0 / JP v7.0.0 / US v7.0.0 / ASIA v6.2.0。GUIの「バージョン」で選択してください。

## 使い方

1. Steam版ゲーム（RF.TekaTeka環境）と、Switch版の `readassets` フォルダを用意します。
2. `tja-to-switch-gui.exe` を起動し、フォルダを指定して変換します。
3. `atmosphere/contents` をSDカードへコピーし、`SDCache` をJKSV等でセーブデータへインポートします。

## 必要なもの

- Windows 10 / 11
- RF.TekaTekaプラグインDLL（リリースzip内の `BepInEx\plugins\RF.TekaTeka`。Steam版ゲーム自体は不要です）
- Switch版の `readassets` フォルダ（`musicdata.unity3d` を含むもの）

## 必要なファイルと配置場所

RF.TekaTekaプラグインもSwitch版 `readassets` も、[TekaTeka-kosoku](https://gitea.tendokyu.moe/shimi/TekaTeka-kosoku) からダウンロードできます。

### RF.TekaTekaプラグインDLL

リリースzipに `BepInEx\plugins\RF.TekaTeka\` として同梱されています。そのまま `tja-to-switch-gui.exe` の隣に置いてください。ソースからビルドする場合やプラグインを更新する場合は、DLL一式（`RF.TekaTeka.dll`、`tja2fumen.dll`、`SonicAudioLib.dll` とその依存DLL）を次の場所に配置します。

```
<ゲームルート>\BepInEx\plugins\RF.TekaTeka\
```

ゲームルートはこのフォルダ（`BepInEx\plugins\RF.TekaTeka\RF.TekaTeka.dll` がある場所）から自動検出されます。明示する場合は環境変数 `GAME_ROOT` を設定してください。

### Switch版 readassets（ベースアセット）

次のどちらかに配置してください。

- `tja-to-switch-gui.exe` の隣に、GUIで選択中のバージョン名のフォルダとして配置します。`switch_base_readassets\`（JP v6.2.0。自動検出されます）、`switch_base_readassets_jp7\`（JP v7.0.0）、`switch_base_readassets_us7\`（US v7.0.0）、`switch_base_readassets_asia62\`（ASIA v6.2.0）。いずれも `musicdata.unity3d` を含むフォルダです。
- 任意の場所に置き、GUIの「ベースアセット」欄でフォルダを指定します。

## 免責事項

個人利用・研究目的で提供されています。導入やデータ改変で生じたいかなる問題についても作者は責任を負いません。オンラインマルチプレイでの改変データ利用は行わないでください。
