# tja-to-switch-converter

PC（Steam 版『太鼓の達人 ドンダフルフェスティバル』＋ RF.TekaTeka 環境）の資産および `.tja` 譜面・音声ファイルを、Nintendo Switch 版向けの UnityFS 楽曲バンドル／`SDCache` 形式へ並列一括変換するためのツールです。

> **注意**: 本リポジトリにはゲーム本体のデータ（`readassets` / `*.unity3d`）、著作権のある楽曲・譜面ファイル、暗号鍵などは一切含まれていません。ご自身が所有するゲームデータおよび `.tja` 譜面をご用意ください。

## 必要環境

- Windows 10 / 11（本ツールは Windows 専用です）
- Rust toolchain（ビルド用。`cargo build --release --workspace`）
- .NET 8 runtime（ブリッジ `Bridge.dll` の実行に必要。ビルドには .NET 8 SDK）
- Steam 版『太鼓の達人 ドンダフルフェスティバル』＋ BepInEx / `RF.TekaTeka` プラグイン（`tja2fumen.dll`, `RF.TekaTeka.dll`, `SonicAudioLib.dll`）— これらのゲーム DLL は同梱されません。ご自身のゲームインストールから実行時に読み込まれます。
- ベースとなる Switch 版 `readassets` フォルダ（`musicdata.unity3d` 等を含むフォルダ）
- 変換したい `.tja` 譜面フォルダ

## ビルド

```powershell
# Rust 側（CLI: tja-to-switch / GUI: tja-to-switch-gui）
cargo build --release --workspace

# .NET ブリッジ（ゲーム DLL ラッパー。出力: crates\bridge\bin\Release\net8.0\Bridge.dll）
dotnet build crates/bridge -c Release
```

そのままダブルクリックで起動できる配布レイアウトを作る場合:

```powershell
.\scripts\package-release.ps1
# 出力: dist\tja-to-switch-win-x64\
#   tja-to-switch-gui.exe（ダブルクリックで起動する GUI 本体）
#   tja-to-switch.exe / Bridge.exe / Bridge.dll / Bridge.runtimeconfig.json
```

ブリッジは .NET の apphost exe（`Bridge.exe`）として同梱され、GUI/CLI から直接起動されます（`Bridge.dll` だけを置いた場合は `dotnet` 経由で起動します）。ブリッジの実行には .NET 8 ランタイムが必要です。

ブリッジの探索順序:

- **GUI** (`tja-to-switch-gui.exe`): `BRIDGE_DLL` 環境変数 → GUI exe と同じフォルダの `Bridge.exe` / `Bridge.dll` → ゲームルート直下 → `BepInEx\plugins\RF.TekaTeka\` フォルダ、の順で自動検出します（`GAME_ROOT` 環境変数もゲームルートのヒントとして使われます）。
- **CLI** (`tja-to-switch.exe`): `BRIDGE_DLL` 環境変数 → 自身と同じフォルダの `Bridge.exe` / `Bridge.dll`、の順で解決します（どちらも無い場合は変換開始前にエラーになります）。`GAME_ROOT` 環境変数もブリッジに伝わります。

配布レイアウトの目安: `tja-to-switch.exe` と `tja-to-switch-gui.exe` と `Bridge.exe`（および `Bridge.dll` / `Bridge.runtimeconfig.json`）を同じフォルダに置くと、GUI はそのままダブルクリックで使え、CLI も環境変数なしで動作します。

## ファイル構成

- `crates/unityfs` : UnityFS バンドルの読み書き・LZ4 圧縮（Rust 移植）
- `crates/converter-core` : TJA 解析、メタデータ規則、Steam 暗号化解除、スロット割当
- `crates/cli` : CLI (`tja-to-switch`)。旧 PowerShell CLI と同じパラメータ
- `crates/gui` : GUI (`tja-to-switch-gui`、egui)
- `crates/bridge` : .NET 8 ブリッジ。Rust からゲーム DLL 呼び出しを NDJSON プロトコル経由で行う薄いラッパー
- `scripts/parity.sh` : 旧 PowerShell CLI と Rust CLI の出力がバイト一致するか検証する parity ゲート
- `scripts/package-release.ps1` : ダブルクリック起動可能な exe 配布レイアウト（`dist\`）をビルドするスクリプト
- `tja_to_switch.ps1` / `tja_to_switch_gui.ps1` / `tja_to_switch.bat` / `tja_to_switch_gui.bat` / `UnityFsHelper.cs` : 旧 PowerShell 版ツール（下記「移行メモ」参照）

## 使い方

### GUI から使う場合
`tja-to-switch-gui.exe` を実行し、各種パス・パック名・プレビュー音声設定などを指定して変換を実行します。`Bridge.dll` が見つからない場合は `BRIDGE_DLL` 環境変数を設定してください。

### CLI から使う場合
```powershell
$env:BRIDGE_DLL = "path\to\Bridge.dll"
.\tja-to-switch.exe `
  --source-dir "path\to\TJAsongs" `
  --base-read-assets-dir "path\to\readassets" `
  --output-dir ".\switch_output" `
  --pack-name "shimix"
```

旧 PowerShell 版と同じ単一ダッシュ形式（`-SourceDir` 等）や `-Switch:$true/$false` 形式も受け付けます。パラメータ一覧は `tja-to-switch.exe --help` を参照してください。

出力先の `switch_output\atmosphere\contents\0100BCA0135A0000` を Switch の SD カードへコピーし、`Cache Data\SDCache.XXXX` をセーブデータ管理ツール（JKSV / DBI 等）でインポートしてください。

## 旧 PowerShell 版について（移行メモ）

Rust 版への移行にあたり、旧 PowerShell CLI（`tja_to_switch.ps1`）との parity ゲート `scripts/parity.sh` を用意しました。同じ入力で両 CLI を実行し、出力ツリーの相対パス＋SHA-256 マニフェストを比較します。

```bash
export TJA_BASE_DIR="..."      # .tja を含むフォルダ
export GAME_ROOT="..."         # Steam ゲームインストールルート
export BASE_READASSETS="..."   # musicdata.unity3d を含む readassets
export BRIDGE_DLL="..."        # ビルド済み Bridge.dll
export PS_SCRIPT=".../tja_to_switch.ps1"  # ゲームツリー内の旧 PS CLI（理由は下記）
bash scripts/parity.sh
```

`PS_SCRIPT` が必要な理由: 旧 PowerShell スクリプトは自身の配置場所から上に辿ってゲームルートを導出するため、`GAME_ROOT` 環境変数では代用できず、ゲームインストールツリー内（例: `<GAME_ROOT>/ESEManager/tja_to_switch/`）に置かれたスクリプトを指定する必要があります。リポジトリをゲームツリーの外に clone した場合はこの指定がないと PS 側の実行が失敗します。なお、両 CLI に渡す `-Limit` は `PARITY_LIMIT` 環境変数で上書きできます（デフォルト: 1）。

**現状（2026-12-12 検証・再検証）**: 初回は 1 曲の実データで 9 ファイル中 7 ファイルのみバイト一致し、`songdata` / `worddata` は JSON の再シリアライズによる浮動小数点トークンの末桁差や `\u00A0` / `\u3000` エスケープ表記の差で不一致でした（パース後の内容は意味的に同一）。その後、Rust 側の書き出しをベーステキストの生トークンを保持する方式（変更のないフィールドは原文スパン verbatim、新規・変更分のみ compact シリアライズ）に揃えて再検証した結果、**parity PASS（9/9 ファイルバイト一致）** を確認しました。

旧 PowerShell 版ファイル（`tja_to_switch.ps1` 等）は、検証範囲がデフォルト `PARITY_LIMIT=1` のため引き続きリポジトリに残置しています。対象曲数を増やした parity が通ることを確認したうえで削除する予定です。

旧 PowerShell 版の使い方:

```powershell
.\tja_to_switch.ps1 `
  -SourceDir "path\to\TJAsongs" `
  -BaseReadAssetsDir "path\to\readassets" `
  -OutputDir ".\switch_output" `
  -PackName "shimix"
```

## テスト / CI

- `cargo test --workspace` : ユニットテストおよびスモークテスト（ゲームデータ不要）
- `cargo clippy --workspace -- -D warnings` / `cargo fmt --check`
- GitHub Actions (`.github/workflows/rust.yml`) が `windows-latest` で上記と `dotnet build crates/bridge -c Release` を実行します。
- ゲームデータを使う parity 診断テスト（`converter-core/tests/diagnostic.rs`）は opt-in の ignored テストです。`TJA_BASE_DIR` と `BRIDGE_DLL` を設定して `cargo test -- --ignored` で実行できます。

## 免責事項

本ツールは個人利用・研究目的で提供されています。導入やデータ改変によって生じたいかなる問題についても作者は責任を負いません。オンラインマルチプレイでの改変データ利用は行わないでください。
