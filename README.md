# tja-to-switch-converter

PC（Steam 版『太鼓の達人 ドンダフルフェスティバル』＋ RF.TekaTeka 環境）の資産および `.tja` 譜面・音声ファイルを、Nintendo Switch 版向けの UnityFS 楽曲バンドル／`SDCache` 形式へ並列一括変換するためのツールです。

> **注意**: 本リポジトリにはゲーム本体のデータ（`readassets` / `*.unity3d`）、著作権のある楽曲・譜面ファイル、暗号鍵などは一切含まれていません。ご自身が所有するゲームデータおよび `.tja` 譜面をご用意ください。

## ファイル構成

- `tja_to_switch.ps1` : 並列 TJA → Switch バンドル／メタデータ変換スクリプト（CLI）
- `tja_to_switch_gui.ps1` : 変換設定・進行状況・個別曲選択に対応した Windows フォーム GUI
- `tja_to_switch.bat` / `tja_to_switch_gui.bat` : 起動用ランチャー
- `UnityFsHelper.cs` : UnityFS 読み書き、LZ4 圧縮、暗号化解除、譜面／音声変換用ヘルパー

## 必要環境

- Windows 10 / 11（PowerShell 7+ または Windows PowerShell 5.1＋.NET）
- Steam 版『太鼓の達人 ドンダフルフェスティバル』＋ BepInEx / `RF.TekaTeka` プラグイン（`tja2fumen.dll`, `RF.TekaTeka.dll`, `SonicAudioLib.dll`）
- ベースとなる Switch 版 `readassets` フォルダ（`musicdata.unity3d` 等を含むフォルダ）
- 変換したい `.tja` 譜面フォルダ

## 対応バージョン

- `-GameVersion JP62`（既定）/ `JP7` / `US7` / `ASIA62` で対象バージョンを切り替えます（GUIでは「バージョン」コンボ）。
- ベースは `switch_base_readassets`（JP62）/ `switch_base_readassets_jp7` / `switch_base_readassets_us7` / `switch_base_readassets_asia62` から読み込みます。各バージョンのRomFSから取得したreadassets一式を配置してください（JP7/US7の `worddata` はJP62版ベースからの代用を含むため、完全版が必要な場合はRomFSダンプで補完してください）。

## 使い方

### GUI から使う場合
`tja_to_switch_gui.bat` を実行し、各種パス・パック名・プレビュー音声設定などを指定して変換を実行します。

### CLI から使う場合
```powershell
.\tja_to_switch.ps1 `
  -SourceDir "path\to\TJAsongs" `
  -BaseReadAssetsDir "path\to\readassets" `
  -OutputDir ".\switch_output" `
  -PackName "shimix"
```

出力先の `switch_output\atmosphere\contents\0100BCA0135A0000` を Switch の SD カードへコピーし、`Cache Data\SDCache.XXXX` をセーブデータ管理ツール（JKSV / DBI 等）でインポートしてください。

## 免責事項

本ツールは個人利用・研究目的で提供されています。導入やデータ改変によって生じたいかなる問題についても作者は責任を負いません。オンラインマルチプレイでの改変データ利用は行わないでください。
