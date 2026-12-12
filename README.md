# tja-to-switch-converter

TJA譜面（自作譜面ファイル）を、Nintendo Switch版『太鼓の達人 ドンダフルフェスティバル』で遊べる形式に変換するツールです。

> ゲーム本体のデータは同梱されていません。ご自身のゲームデータと `.tja` ファイルを用意してください。

## できること

- TJA譜面・音声をSwitch用キャッシュ（SDCache）に一括変換
- GUI（ダブルクリック起動）とCLIの両対応、並列処理で高速

## 対応バージョン

JP v6.2.0 / JP v7.0.0 / US v7.0.0 / ASIA v6.2.0 に対応しています。GUIの「バージョン」またはCLIの `--game-version` で選んでください。

## 使い方

1. Steam版『太鼓の達人 ドンダフルフェスティバル』+ RF.TekaTeka 環境と、Switch版の `readassets` フォルダ（`musicdata.unity3d` を含むフォルダ）を用意します。
2. `tja-to-switch-gui.exe` を起動し、TJAフォルダ・ベース・出力先を指定して変換します。
3. 出力された `atmosphere/contents` をSDカードへコピーし、`Cache Data` の `SDCache` をJKSV等でセーブデータへインポートします。

CLIでも同じ変換ができます（`tja-to-switch.exe --help` 参照）。

## 必要なもの

- Windows 10 / 11
- .NET 8 ランタイム（変換用ブリッジの実行に必要）
- Steam版ゲーム + RF.TekaTeka（BepInEx）

## ビルド（開発者向け）

```powershell
cargo build --release --workspace
dotnet build crates/bridge -c Release
.\scripts\package-release.ps1   # dist\tja-to-switch-win-x64\ を生成
```

## 免責事項

個人利用・研究目的で提供されています。導入やデータ改変で生じたいかなる問題についても作者は責任を負いません。オンラインマルチプレイでの改変データ利用は行わないでください。
