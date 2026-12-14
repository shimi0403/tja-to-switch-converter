# tja-to-switch-converter

**日本語** | [English](README.md)

TJA譜面をNintendo Switch版『太鼓の達人 ドンダフルフェスティバル』用のRomFSデータ（`atmosphere/contents/<TitleID>/romfs/Data/StreamingAssets/Cache/`）へ直接変換するツールです。

## 必要なもの

- Windows 10 / 11
- Switch本体への [shimix-taiko-patch](https://github.com/shimi0403/shimix-taiko-patch) **v1.2.0以上**（`romfs_cache`）の導入
- `tja2fumen.dll`（リリースzipに同梱。`tja-to-switch-gui.exe` と同じフォルダに配置、または環境変数 `TJA2FUMEN_DLL` で指定。[TekaTeka-kosoku](https://gitea.tendokyu.moe/shimi/TekaTeka-kosoku) からも入手可）。Steam版ゲーム、`BepInEx`、`RF.TekaTeka.dll`、`SonicAudioLib.dll` は不要です。
- Switch版の `readassets` フォルダ（`musicdata.unity3d` を含むもの。[TekaTeka-kosoku](https://gitea.tendokyu.moe/shimi/TekaTeka-kosoku)）

## 対応バージョンとベースアセット配置

`tja-to-switch-gui.exe` と同じ場所に以下のフォルダ名で配置するか、GUIの「ベースアセット」で任意のフォルダを指定してください。

- **JP v6.2.0**: `switch_base_readassets\`
- **JP v7.0.0**: `switch_base_readassets_jp7\`
- **US v7.0.0**: `switch_base_readassets_us7\`
- **ASIA v6.2.0**: `switch_base_readassets_asia62\`

## 使い方

1. **Switch側の事前準備（初回のみ）**
   - Switch本体に [shimix-taiko-patch](https://github.com/shimi0403/shimix-taiko-patch)（**v1.2.0以上**）を導入してください。
2. **ツールの展開**
   - [Releases](https://github.com/shimi0403/tja-to-switch-converter/releases) から最新版の zip（`tja-to-switch-v1.2.0-win-x64.zip`）をダウンロードして任意のフォルダに解凍します。
   - 同じフォルダ内に `tja-to-switch-gui.exe`、`Bridge.exe`、`tja2fumen.dll` が揃っていることを確認してください。
3. **ベースアセット（`readassets`）の配置**
   - [TekaTeka-kosoku](https://gitea.tendokyu.moe/shimi/TekaTeka-kosoku) からお使いのSwitch版ゲームと同じバージョンの `readassets` フォルダ（中に `musicdata.unity3d` があるもの）を用意し、`tja-to-switch-gui.exe` と同じフォルダへ上記「対応バージョンとベースアセット配置」のフォルダ名（例: 日本版 v7.0.0 なら `switch_base_readassets_jp7`）で配置します（GUIの「ベースアセット」から別フォルダを指定することもできます）。
4. **GUIで譜面を変換**
   1. `tja-to-switch-gui.exe` をダブルクリックして起動します。
   2. **譜面フォルダ** に、変換したい `.tja` ファイルと音源（`.ogg` / `.wav` / `.mp3`）が入っているフォルダを指定します（ジャンル別フォルダごとの自動読み込みに対応）。
   3. **タイトルID** と **バージョン** をご自身のSwitch版ソフトに合わせます（例: 日本版 v7.0.0 なら `0100BCA0135A0000 (日本版)` と `JP7`）。
   4. 曲一覧またはジャンルチェックボックスから変換したい曲にチェックを入れます（後から曲を追加する場合は **未変換のみ選択** ボタンを押すと未変換曲だけ自動選択できます）。プレビュー再生が不要で変換を速く終わらせたい場合は **プレビュー音源を省略 (高速)** にチェックします。
   5. **変換を実行** をクリックし、ログに `=== Conversion completed successfully ===` と表示されるまで待ちます。
5. **SwitchのSDカードへコピー**
   - **出力フォルダを開く** をクリックし、出力された `atmosphere` フォルダをそのままSwitchのSDカード直下（ルート）へコピー（上書き・統合）してください。
   - 変換前に **SDカード同期先 (任意)** へSDカードのドライブ（例: `E:\`）を指定しておけば、変換後に自動コピーされます。
   - コピー後はそのままゲームを起動するだけで追加曲が反映されます（`SDCache` の4GB分割やJKSV / DBIを使ったセーブデータへのインポート作業は不要です）。

## 免責事項

個人利用・研究目的限定です。利用は自己責任で行い、オンラインでは使用しないでください。
