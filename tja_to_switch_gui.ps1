param(
    [switch]$TestMode,
    [string]$Lang = "ja"
)

$ErrorActionPreference = "Stop"

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
[System.Windows.Forms.Application]::EnableVisualStyles()

Add-Type -TypeDefinition @"
using System;
using System.Collections.Concurrent;
using System.Diagnostics;
using System.Text;

public class AsyncProcessRunner {
    private Process _proc;
    public readonly ConcurrentQueue<string> Lines = new ConcurrentQueue<string>();
    public volatile bool IsRunning = false;
    public int ExitCode = 0;

    public void Start(string fileName, string arguments, string workingDir) {
        if (IsRunning) throw new InvalidOperationException("Process is already running.");
        string tmp;
        while (Lines.TryDequeue(out tmp)) {}
        ExitCode = 0;
        IsRunning = true;

        var psi = new ProcessStartInfo {
            FileName = fileName,
            Arguments = arguments,
            WorkingDirectory = workingDir,
            UseShellExecute = false,
            CreateNoWindow = true,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            StandardOutputEncoding = Encoding.UTF8,
            StandardErrorEncoding = Encoding.UTF8
        };

        _proc = new Process { StartInfo = psi, EnableRaisingEvents = true };
        _proc.OutputDataReceived += (s, e) => { if (e.Data != null) Lines.Enqueue(e.Data); };
        _proc.ErrorDataReceived += (s, e) => { if (e.Data != null) Lines.Enqueue("[ERR] " + e.Data); };
        _proc.Exited += (s, e) => {
            try { ExitCode = _proc.ExitCode; } catch {}
            IsRunning = false;
        };
        _proc.Start();
        _proc.BeginOutputReadLine();
        _proc.BeginErrorReadLine();
    }

    public void Kill() {
        try {
            if (_proc != null && !_proc.HasExited) {
                _proc.Kill(true);
            }
        } catch {}
    }
}
"@

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$gameRoot = Split-Path -Parent $scriptDir
for ($up = 0; $up -lt 4; $up++) {
    if ((Test-Path (Join-Path $gameRoot "TekaSongs")) -and (Test-Path (Join-Path $gameRoot "BepInEx"))) { break }
    $gameRoot = Split-Path -Parent $gameRoot
}
$converterScript = Join-Path $scriptDir "tja_to_switch.ps1"

Add-Type -Path (Join-Path $scriptDir "UnityFsHelper.cs")

$defaultSource = Join-Path $gameRoot "TekaSongs\TJAsongs"
$customBase = Join-Path $scriptDir "switch_base_readassets"
$desktopShin = Join-Path ([Environment]::GetFolderPath("Desktop")) "ShinUltramix-v8"
$defaultBase = if (Test-Path (Join-Path $customBase "musicdata.unity3d")) {
    $customBase
} elseif (Test-Path $desktopShin) {
    $desktopShin
} else {
    ""
}
$defaultTitleIdItem = "0100BCA0135A0000 (JP 日本版)"
$defaultOutput = Join-Path $scriptDir "switch_output"

# Load MurmurHash2 from RF.TekaTeka.dll if available for fast "Select Unconverted" check
$murmurHashMethod = $null
$pluginDir = Join-Path $gameRoot "BepInEx\plugins\RF.TekaTeka"
$tekaDll = Join-Path $pluginDir "RF.TekaTeka.dll"
if (Test-Path $tekaDll) {
    try {
        $bepCore = Join-Path $gameRoot "BepInEx\core"
        $interopDir = Join-Path $gameRoot "BepInEx\interop"
        foreach ($d in @($bepCore, $interopDir, $pluginDir)) {
            if (Test-Path $d) {
                Get-ChildItem $d -Filter "*.dll" | ForEach-Object {
                    try { [System.Reflection.Assembly]::LoadFrom($_.FullName) | Out-Null } catch {}
                }
            }
        }
        $tekaAsm = [System.Reflection.Assembly]::LoadFrom($tekaDll)
        $mhType = $tekaAsm.GetType("TekaTeka._3rdParty.MurmurHash2")
        if ($null -ne $mhType) {
            $murmurHashMethod = $mhType.GetMethod("Hash", [System.Reflection.BindingFlags]::Public -bor [System.Reflection.BindingFlags]::Static, $null, [type[]]@([byte[]]), $null)
        }
    } catch {}
}

# Form layout
$form = New-Object System.Windows.Forms.Form
$form.Text = "TJA -> Switch (ドンダフルフェスティバル) 変換ツール - By shimi"
$form.Size = New-Object System.Drawing.Size(940, 800)
$form.MinimumSize = New-Object System.Drawing.Size(860, 700)
$form.StartPosition = "CenterScreen"
$form.Font = New-Object System.Drawing.Font("Meiryo UI", 9)

# --- Top Panel: Path Configuration ---
$grpPaths = New-Object System.Windows.Forms.GroupBox
$grpPaths.Text = "パス設定"
$grpPaths.Location = New-Object System.Drawing.Point(12, 10)
$grpPaths.Size = New-Object System.Drawing.Size(900, 140)
$grpPaths.Anchor = "Top, Left, Right"
$form.Controls.Add($grpPaths)

function Add-PathRow($parent, $y, $labelText, $defaultValue, $isCombo = $false) {
    $lbl = New-Object System.Windows.Forms.Label
    $lbl.Text = $labelText
    $lbl.Location = New-Object System.Drawing.Point(10, ($y + 3))
    $lbl.Size = New-Object System.Drawing.Size(155, 20)
    $parent.Controls.Add($lbl)

    if ($isCombo) {
        $ctrl = New-Object System.Windows.Forms.ComboBox
        $ctrl.DropDownStyle = "DropDown"
    } else {
        $ctrl = New-Object System.Windows.Forms.TextBox
    }
    $ctrl.Text = $defaultValue
    $ctrl.Location = New-Object System.Drawing.Point(170, $y)
    $ctrl.Size = New-Object System.Drawing.Size(630, 23)
    $ctrl.Anchor = "Top, Left, Right"
    $parent.Controls.Add($ctrl)

    $btn = New-Object System.Windows.Forms.Button
    $btn.Text = "参照..."
    $btn.Location = New-Object System.Drawing.Point(810, ($y - 1))
    $btn.Size = New-Object System.Drawing.Size(75, 25)
    $btn.Anchor = "Top, Right"
    $parent.Controls.Add($btn)

    return @{ Label = $lbl; Input = $ctrl; Button = $btn }
}

$rowSource = Add-PathRow $grpPaths 22 "TJA曲フォルダ:" $defaultSource
$rowBase   = Add-PathRow $grpPaths 50 "ベース ReadAssets:" $defaultBase
$rowOutput = Add-PathRow $grpPaths 78 "出力先ルート:" $defaultOutput
$rowSD     = Add-PathRow $grpPaths 106 "SDカード同期先(任意):" "" $true

function Populate-Drives {
    $cur = $rowSD.Input.Text
    $rowSD.Input.Items.Clear()
    [void]$rowSD.Input.Items.Add("")
    foreach ($d in [System.IO.DriveInfo]::GetDrives()) {
        if ($d.IsReady -and $d.DriveType -eq [System.IO.DriveType]::Removable) {
            [void]$rowSD.Input.Items.Add($d.RootDirectory.FullName)
        }
    }
    $rowSD.Input.Text = $cur
}
Populate-Drives

function Browse-Folder($targetCtrl, $desc) {
    $dlg = New-Object System.Windows.Forms.FolderBrowserDialog
    $dlg.Description = $desc
    if (-not [string]::IsNullOrWhiteSpace($targetCtrl.Text) -and (Test-Path $targetCtrl.Text)) {
        $dlg.SelectedPath = $targetCtrl.Text
    }
    if ($dlg.ShowDialog($form) -eq [System.Windows.Forms.DialogResult]::OK) {
        $targetCtrl.Text = $dlg.SelectedPath
    }
    $dlg.Dispose()
}

$rowSource.Button.Add_Click({ Browse-Folder $rowSource.Input "TJA曲フォルダを選択"; Load-TjaList })
$rowBase.Button.Add_Click({ Browse-Folder $rowBase.Input "ベース readassets (musicdata.unity3d) を含むフォルダを選択" })
$rowOutput.Button.Add_Click({ Browse-Folder $rowOutput.Input "出力先ルートフォルダを選択" })
$rowSD.Button.Add_Click({ Populate-Drives; Browse-Folder $rowSD.Input "Switch SDカードのルート (例: E:\) を選択" })

# --- Middle Panel: Song List ---
$grpSongs = New-Object System.Windows.Forms.GroupBox
$grpSongs.Text = "変換する曲を選択"
$grpSongs.Location = New-Object System.Drawing.Point(12, 155)
$grpSongs.Size = New-Object System.Drawing.Size(900, 287)
$grpSongs.Anchor = "Top, Bottom, Left, Right"
$form.Controls.Add($grpSongs)

$lblSearch = New-Object System.Windows.Forms.Label
$lblSearch.Text = "検索:"
$lblSearch.Location = New-Object System.Drawing.Point(10, 25)
$lblSearch.Size = New-Object System.Drawing.Size(40, 20)
$grpSongs.Controls.Add($lblSearch)

$txtSearch = New-Object System.Windows.Forms.TextBox
$txtSearch.Location = New-Object System.Drawing.Point(52, 22)
$txtSearch.Size = New-Object System.Drawing.Size(270, 23)
$grpSongs.Controls.Add($txtSearch)

$btnReload = New-Object System.Windows.Forms.Button
$btnReload.Text = "再読込"
$btnReload.Location = New-Object System.Drawing.Point(330, 21)
$btnReload.Size = New-Object System.Drawing.Size(75, 25)
$grpSongs.Controls.Add($btnReload)

$btnCheckAll = New-Object System.Windows.Forms.Button
$btnCheckAll.Text = "表示分を全選択"
$btnCheckAll.Location = New-Object System.Drawing.Point(412, 21)
$btnCheckAll.Size = New-Object System.Drawing.Size(110, 25)
$grpSongs.Controls.Add($btnCheckAll)

$btnUncheckAll = New-Object System.Windows.Forms.Button
$btnUncheckAll.Text = "全解除"
$btnUncheckAll.Location = New-Object System.Drawing.Point(528, 21)
$btnUncheckAll.Size = New-Object System.Drawing.Size(70, 25)
$grpSongs.Controls.Add($btnUncheckAll)

$btnSelectUnconverted = New-Object System.Windows.Forms.Button
$btnSelectUnconverted.Text = "未変換のみ選択"
$btnSelectUnconverted.Location = New-Object System.Drawing.Point(604, 21)
$btnSelectUnconverted.Size = New-Object System.Drawing.Size(115, 25)
$grpSongs.Controls.Add($btnSelectUnconverted)

$lblCount = New-Object System.Windows.Forms.Label
$lblCount.Text = "選択: 0 / 0 曲"
$lblCount.Location = New-Object System.Drawing.Point(728, 25)
$lblCount.Size = New-Object System.Drawing.Size(162, 20)
$lblCount.TextAlign = "MiddleRight"
$lblCount.Anchor = "Top, Right"
$grpSongs.Controls.Add($lblCount)

$pnlGenres = New-Object System.Windows.Forms.FlowLayoutPanel
$pnlGenres.Location = New-Object System.Drawing.Point(10, 50)
$pnlGenres.Size = New-Object System.Drawing.Size(880, 80)
$pnlGenres.Anchor = "Top, Left, Right"
$pnlGenres.AutoScroll = $true
$pnlGenres.WrapContents = $true
$pnlGenres.BorderStyle = "FixedSingle"
$grpSongs.Controls.Add($pnlGenres)

$lvSongs = New-Object System.Windows.Forms.ListView
$lvSongs.Location = New-Object System.Drawing.Point(10, 136)
$lvSongs.Size = New-Object System.Drawing.Size(880, 141)
$lvSongs.Anchor = "Top, Bottom, Left, Right"
$lvSongs.View = "Details"
$lvSongs.CheckBoxes = $true
$lvSongs.FullRowSelect = $true
$lvSongs.GridLines = $true
$colTitle = $lvSongs.Columns.Add("曲名 (タイトル)", 280)
$colGenre = $lvSongs.Columns.Add("ジャンル / 親フォルダ", 160)
$colPath  = $lvSongs.Columns.Add("ファイルパス", 420)
$grpSongs.Controls.Add($lvSongs)

# --- Options Panel ---
$grpOpts = New-Object System.Windows.Forms.GroupBox
$grpOpts.Text = "shimix 変換オプション (完全独立キャッシュ方式 / UnityFS + 自動4GB分割)"
$grpOpts.Location = New-Object System.Drawing.Point(12, 447)
$grpOpts.Size = New-Object System.Drawing.Size(900, 128)
$grpOpts.Anchor = "Bottom, Left, Right"
$form.Controls.Add($grpOpts)

$lblTid = New-Object System.Windows.Forms.Label
$lblTid.Text = "Title ID:"
$lblTid.Location = New-Object System.Drawing.Point(12, 24)
$lblTid.Size = New-Object System.Drawing.Size(55, 20)
$grpOpts.Controls.Add($lblTid)

$cmbTid = New-Object System.Windows.Forms.ComboBox
$cmbTid.DropDownStyle = "DropDown"
[void]$cmbTid.Items.Add("0100BCA0135A0000 (JP 日本版)")
[void]$cmbTid.Items.Add("01006B0016AD6000 (US/EU 北米・欧州版)")
[void]$cmbTid.Items.Add("01002460135A4000 (ASIA アジア版)")
$cmbTid.Text = $defaultTitleIdItem
$cmbTid.Location = New-Object System.Drawing.Point(70, 21)
$cmbTid.Size = New-Object System.Drawing.Size(260, 23)
$grpOpts.Controls.Add($cmbTid)

$chkSkipPreview = New-Object System.Windows.Forms.CheckBox
$chkSkipPreview.Text = "プレビュー音源を省略 (高速)"
$chkSkipPreview.Checked = $false
$chkSkipPreview.Location = New-Object System.Drawing.Point(345, 22)
$chkSkipPreview.Size = New-Object System.Drawing.Size(195, 22)
$grpOpts.Controls.Add($chkSkipPreview)

$chkForce = New-Object System.Windows.Forms.CheckBox
$chkForce.Text = "強制再変換 (-Force)"
$chkForce.Checked = $false
$chkForce.Location = New-Object System.Drawing.Point(550, 22)
$chkForce.Size = New-Object System.Drawing.Size(155, 22)
$grpOpts.Controls.Add($chkForce)

$chkReset = New-Object System.Windows.Forms.CheckBox
$chkReset.Text = "出力DBを初期化 (-Reset)"
$chkReset.Checked = $false
$chkReset.Location = New-Object System.Drawing.Point(710, 22)
$chkReset.Size = New-Object System.Drawing.Size(180, 22)
$grpOpts.Controls.Add($chkReset)

$lblStartSlot = New-Object System.Windows.Forms.Label
$lblStartSlot.Text = "開始スロット:"
$lblStartSlot.Location = New-Object System.Drawing.Point(12, 53)
$lblStartSlot.Size = New-Object System.Drawing.Size(82, 20)
$grpOpts.Controls.Add($lblStartSlot)

$numStartSlot = New-Object System.Windows.Forms.NumericUpDown
$numStartSlot.Minimum = 1
$numStartSlot.Maximum = 98
$numStartSlot.Value = 1
$numStartSlot.Location = New-Object System.Drawing.Point(96, 50)
$numStartSlot.Size = New-Object System.Drawing.Size(55, 23)
$grpOpts.Controls.Add($numStartSlot)

$lblMaxSlotMB = New-Object System.Windows.Forms.Label
$lblMaxSlotMB.Text = "スロット上限(MB):"
$lblMaxSlotMB.Location = New-Object System.Drawing.Point(165, 53)
$lblMaxSlotMB.Size = New-Object System.Drawing.Size(105, 20)
$grpOpts.Controls.Add($lblMaxSlotMB)

$numMaxSlotMB = New-Object System.Windows.Forms.NumericUpDown
$numMaxSlotMB.Minimum = 1
$numMaxSlotMB.Maximum = 3900
$numMaxSlotMB.Value = 3800
$numMaxSlotMB.Location = New-Object System.Drawing.Point(274, 50)
$numMaxSlotMB.Size = New-Object System.Drawing.Size(65, 23)
$grpOpts.Controls.Add($numMaxSlotMB)

$lblStartUid = New-Object System.Windows.Forms.Label
$lblStartUid.Text = "開始UniqueId:"
$lblStartUid.Location = New-Object System.Drawing.Point(355, 53)
$lblStartUid.Size = New-Object System.Drawing.Size(90, 20)
$grpOpts.Controls.Add($lblStartUid)

$numStartUid = New-Object System.Windows.Forms.NumericUpDown
$numStartUid.Minimum = 0
$numStartUid.Maximum = 99999
$numStartUid.Value = 0
$numStartUid.Location = New-Object System.Drawing.Point(448, 50)
$numStartUid.Size = New-Object System.Drawing.Size(72, 23)
$grpOpts.Controls.Add($numStartUid)

$lblMaxUid = New-Object System.Windows.Forms.Label
$lblMaxUid.Text = "上限UniqueId:"
$lblMaxUid.Location = New-Object System.Drawing.Point(535, 53)
$lblMaxUid.Size = New-Object System.Drawing.Size(90, 20)
$grpOpts.Controls.Add($lblMaxUid)

$numMaxUid = New-Object System.Windows.Forms.NumericUpDown
$numMaxUid.Minimum = 1
$numMaxUid.Maximum = 99999
$numMaxUid.Value = 9999
$numMaxUid.Location = New-Object System.Drawing.Point(628, 50)
$numMaxUid.Size = New-Object System.Drawing.Size(72, 23)
$grpOpts.Controls.Add($numMaxUid)

$lblParallel = New-Object System.Windows.Forms.Label
$lblParallel.Text = "並列数:"
$lblParallel.Location = New-Object System.Drawing.Point(714, 53)
$lblParallel.Size = New-Object System.Drawing.Size(48, 20)
$grpOpts.Controls.Add($lblParallel)

$numParallel = New-Object System.Windows.Forms.NumericUpDown
$numParallel.Minimum = 1
$numParallel.Maximum = [Math]::Max(1, [Environment]::ProcessorCount)
$numParallel.Value = [Math]::Max(1, [Math]::Min([Environment]::ProcessorCount, 12))
$numParallel.Location = New-Object System.Drawing.Point(765, 50)
$numParallel.Size = New-Object System.Drawing.Size(55, 23)
$grpOpts.Controls.Add($numParallel)

$chkSkipDuplicates = New-Object System.Windows.Forms.CheckBox
$chkSkipDuplicates.Text = "重複曲をスキップ (既存/同名)"
$chkSkipDuplicates.Checked = $true
$chkSkipDuplicates.Location = New-Object System.Drawing.Point(12, 78)
$chkSkipDuplicates.Size = New-Object System.Drawing.Size(220, 22)
$grpOpts.Controls.Add($chkSkipDuplicates)

$chkExcludeNonStd = New-Object System.Windows.Forms.CheckBox
$chkExcludeNonStd.Text = "道場・タワー・ジャンル不明を除外"
$chkExcludeNonStd.Checked = $true
$chkExcludeNonStd.Location = New-Object System.Drawing.Point(245, 78)
$chkExcludeNonStd.Size = New-Object System.Drawing.Size(250, 22)
$grpOpts.Controls.Add($chkExcludeNonStd)

$lblLang = New-Object System.Windows.Forms.Label
$lblLang.Text = "言語 / Lang:"
$lblLang.Location = New-Object System.Drawing.Point(515, 80)
$lblLang.Size = New-Object System.Drawing.Size(85, 20)
$grpOpts.Controls.Add($lblLang)

$cmbLang = New-Object System.Windows.Forms.ComboBox
$cmbLang.DropDownStyle = "DropDownList"
[void]$cmbLang.Items.Add("日本語")
[void]$cmbLang.Items.Add("English")
$cmbLang.SelectedIndex = if ($Lang -eq "en") { 1 } else { 0 }
$cmbLang.Location = New-Object System.Drawing.Point(604, 77)
$cmbLang.Size = New-Object System.Drawing.Size(105, 23)
$grpOpts.Controls.Add($cmbLang)

$lblNote = New-Object System.Windows.Forms.Label
$lblNote.Text = "※ shimix 完全独立モード (By shimi): 本編曲＋選択TJAのみ出力し、3,800MBごとに SDCache.0001〜0098 へ自動分割します。"
$lblNote.ForeColor = [System.Drawing.Color]::DimGray
$lblNote.Location = New-Object System.Drawing.Point(12, 103)
$lblNote.Size = New-Object System.Drawing.Size(875, 20)
$lblNote.Anchor = "Top, Left, Right"
$grpOpts.Controls.Add($lblNote)

# --- Bottom Panel: Run / Progress / Log ---
$btnRun = New-Object System.Windows.Forms.Button
$btnRun.Text = "変換を実行"
$btnRun.BackColor = [System.Drawing.Color]::FromArgb(0, 120, 215)
$btnRun.ForeColor = [System.Drawing.Color]::White
$btnRun.FlatStyle = "Flat"
$btnRun.Location = New-Object System.Drawing.Point(12, 582)
$btnRun.Size = New-Object System.Drawing.Size(115, 30)
$btnRun.Anchor = "Bottom, Left"
$form.Controls.Add($btnRun)

$btnStop = New-Object System.Windows.Forms.Button
$btnStop.Text = "中止"
$btnStop.Enabled = $false
$btnStop.Location = New-Object System.Drawing.Point(133, 582)
$btnStop.Size = New-Object System.Drawing.Size(65, 30)
$btnStop.Anchor = "Bottom, Left"
$form.Controls.Add($btnStop)

$btnOpenOut = New-Object System.Windows.Forms.Button
$btnOpenOut.Text = "出力フォルダを開く"
$btnOpenOut.Location = New-Object System.Drawing.Point(205, 582)
$btnOpenOut.Size = New-Object System.Drawing.Size(128, 30)
$btnOpenOut.Anchor = "Bottom, Left"
$form.Controls.Add($btnOpenOut)

$btnOpenCache = New-Object System.Windows.Forms.Button
$btnOpenCache.Text = "キャッシュを開く"
$btnOpenCache.Location = New-Object System.Drawing.Point(340, 582)
$btnOpenCache.Size = New-Object System.Drawing.Size(118, 30)
$btnOpenCache.Anchor = "Bottom, Left"
$form.Controls.Add($btnOpenCache)

$progressBar = New-Object System.Windows.Forms.ProgressBar
$progressBar.Location = New-Object System.Drawing.Point(466, 585)
$progressBar.Size = New-Object System.Drawing.Size(284, 24)
$progressBar.Anchor = "Bottom, Left, Right"
$form.Controls.Add($progressBar)

$lblStatus = New-Object System.Windows.Forms.Label
$lblStatus.Text = "待機中"
$lblStatus.Location = New-Object System.Drawing.Point(758, 587)
$lblStatus.Size = New-Object System.Drawing.Size(154, 20)
$lblStatus.Anchor = "Bottom, Right"
$form.Controls.Add($lblStatus)

$txtLog = New-Object System.Windows.Forms.TextBox
$txtLog.Multiline = $true
$txtLog.ReadOnly = $true
$txtLog.ScrollBars = "Vertical"
$txtLog.BackColor = [System.Drawing.Color]::FromArgb(24, 24, 24)
$txtLog.ForeColor = [System.Drawing.Color]::Gainsboro
$txtLog.Font = New-Object System.Drawing.Font("Consolas", 9)
$txtLog.Location = New-Object System.Drawing.Point(12, 618)
$txtLog.Size = New-Object System.Drawing.Size(900, 130)
$txtLog.Anchor = "Bottom, Left, Right"
$form.Controls.Add($txtLog)

# --- Data & State ---
$script:allSongs = @()
$script:checkedPaths = New-Object "System.Collections.Generic.HashSet[string]" ([System.StringComparer]::OrdinalIgnoreCase)
$script:isUpdatingList = $false
$script:isUpdatingGenres = $false
$script:genreBoxes = @()
$script:genrePrevState = @{}
$script:genrePaths = @{}
$script:itemByPath = @{}
$script:genreTip = $null
$script:runner = New-Object AsyncProcessRunner
$script:selectedTmpFile = Join-Path $env:TEMP "tja_switch_selected.txt"
$script:currentLang = if ($Lang -eq "en") { "en" } else { "ja" }

$script:i18n = @{
    ja = @{
        FormTitle      = "shimix - TJA -> Switch (ドンダフルフェスティバル) 変換ツール - By shimi"
        GrpPaths       = "パス設定"
        LblSource      = "TJA曲フォルダ:"
        LblBase        = "ベース ReadAssets:"
        LblOutput      = "出力先ルート:"
        LblSD          = "SDカード同期先(任意):"
        Browse         = "参照..."
        GrpSongs       = "変換する曲を選択"
        LblSearch      = "検索:"
        Reload         = "再読込"
        CheckAll       = "表示分を全選択"
        UncheckAll     = "全解除"
        SelectUnconv   = "未変換のみ選択"
        ColTitle       = "曲名 (タイトル)"
        ColGenre       = "ジャンル / 親フォルダ"
        ColPath        = "ファイルパス"
        GrpOpts        = "shimix 変換オプション (完全独立キャッシュ方式 / UnityFS + 自動4GB分割)"
        LblTid         = "Title ID:"
        SkipPreview    = "プレビュー音源を省略 (高速)"
        Force          = "強制再変換 (-Force)"
        Reset          = "出力DBを初期化 (-Reset)"
        LblStartSlot   = "開始スロット:"
        LblMaxSlotMB   = "スロット上限(MB):"
        LblStartUid    = "開始UniqueId:"
        LblMaxUid      = "上限UniqueId:"
        LblParallel    = "並列数:"
        SkipDuplicates = "重複曲をスキップ (既存/同名)"
        ExcludeNonStd  = "道場・タワー・ジャンル不明を除外"
        Note           = "※ shimix 完全独立モード (By shimi): 本編曲＋選択TJAのみ出力し、3,800MBごとに SDCache.0001〜0098 へ自動分割します。"
        BtnRun         = "変換を実行"
        BtnStop        = "中止"
        BtnOpenOut     = "出力フォルダを開く"
        BtnOpenCache   = "キャッシュを開く"
        StatusIdle     = "待機中"
        StatusStarting = "変換開始..."
        StatusDone     = "完了"
        StatusSongs    = "曲"
        CountFmt       = "選択: {0} / {1} 曲"
        WarnNoSong     = "変換する曲を1つ以上チェックしてください。"
        ConfirmTitle   = "確認"
        InfoTitle      = "情報"
        NoOutDir       = "出力フォルダがまだ作成されていません: {0}"
        NoCacheDir     = "キャッシュフォルダがまだ作成されていません: {0}"
        LogLoaded      = "[INFO] {0} 件の .tja を読み込みました。"
        LogUnconv      = "[INFO] 未変換の曲 ({0} 曲) を選択しました。（同名重複曲は変換実行時に自動スキップされます）"
        LogDoneOk      = "=== 変換が正常終了しました ==="
        LogDoneCode    = "=== 処理が終了しました (ExitCode: {0}) ==="
        LogStopped     = "[INFO] ユーザーにより中止されました。"
    }
    en = @{
        FormTitle      = "shimix - TJA -> Switch (Rhythm Festival) Converter - By shimi"
        GrpPaths       = "Path Settings"
        LblSource      = "TJA Songs Folder:"
        LblBase        = "Base ReadAssets:"
        LblOutput      = "Output Root Folder:"
        LblSD          = "SD Sync Drive (Opt):"
        Browse         = "Browse..."
        GrpSongs       = "Select Songs to Convert"
        LblSearch      = "Search:"
        Reload         = "Reload"
        CheckAll       = "Select Visible"
        UncheckAll     = "Clear All"
        SelectUnconv   = "Select Unconverted"
        ColTitle       = "Song Title"
        ColGenre       = "Genre / Folder"
        ColPath        = "File Path"
        GrpOpts        = "shimix Options (Standalone Cache Mode / UnityFS + Auto 4GB Split)"
        LblTid         = "Title ID:"
        SkipPreview    = "Skip Preview Audio (Fast)"
        Force          = "Force Rebuild (-Force)"
        Reset          = "Reset Output DB (-Reset)"
        LblStartSlot   = "Start Slot:"
        LblMaxSlotMB   = "Max Slot (MB):"
        LblStartUid    = "Start UniqueId:"
        LblMaxUid      = "Max UniqueId:"
        LblParallel    = "Threads:"
        SkipDuplicates = "Skip Duplicate Titles"
        ExcludeNonStd  = "Exclude Dojo / Tower / Unknown"
        Note           = "* shimix Standalone Mode (By shimi): Exports base game + selected TJAs, auto-split at 3,800 MB into SDCache.0001..0098."
        BtnRun         = "Convert"
        BtnStop        = "Stop"
        BtnOpenOut     = "Open Output"
        BtnOpenCache   = "Open Cache"
        StatusIdle     = "Idle"
        StatusStarting = "Starting..."
        StatusDone     = "Done"
        StatusSongs    = "songs"
        CountFmt       = "Selected: {0} / {1}"
        WarnNoSong     = "Please check at least one song to convert."
        ConfirmTitle   = "Confirm"
        InfoTitle      = "Info"
        NoOutDir       = "Output folder does not exist yet: {0}"
        NoCacheDir     = "Cache Data folder does not exist yet: {0}"
        LogLoaded      = "[INFO] Loaded {0} .tja file(s)."
        LogUnconv      = "[INFO] Selected {0} unconverted song(s). (Duplicate titles will be skipped during conversion.)"
        LogDoneOk      = "=== Conversion completed successfully ==="
        LogDoneCode    = "=== Process finished (ExitCode: {0}) ==="
        LogStopped     = "[INFO] Cancelled by user."
    }
}

function Tr([string]$key) {
    $dict = $script:i18n[$script:currentLang]
    if ($dict.ContainsKey($key)) { return $dict[$key] }
    return $key
}

function Get-SelectedTitleId {
    return ($cmbTid.Text.Trim() -split '\s+')[0]
}

function Append-Log([string]$msg) {
    $txtLog.AppendText($msg + [Environment]::NewLine)
}

function Update-CountLabel {
    $lblCount.Text = ((Tr "CountFmt") -f $script:checkedPaths.Count, $script:allSongs.Count)
}

function Apply-Language([string]$code) {
    $script:currentLang = if ($code -eq "en") { "en" } else { "ja" }
    $form.Text = Tr "FormTitle"
    $grpPaths.Text = Tr "GrpPaths"
    $rowSource.Label.Text = Tr "LblSource"
    $rowBase.Label.Text   = Tr "LblBase"
    $rowOutput.Label.Text = Tr "LblOutput"
    $rowSD.Label.Text     = Tr "LblSD"
    foreach ($r in @($rowSource, $rowBase, $rowOutput, $rowSD)) { $r.Button.Text = Tr "Browse" }

    $grpSongs.Text = Tr "GrpSongs"
    $lblSearch.Text = Tr "LblSearch"
    $btnReload.Text = Tr "Reload"
    $btnCheckAll.Text = Tr "CheckAll"
    $btnUncheckAll.Text = Tr "UncheckAll"
    $btnSelectUnconverted.Text = Tr "SelectUnconv"
    $colTitle.Text = Tr "ColTitle"
    $colGenre.Text = Tr "ColGenre"
    $colPath.Text  = Tr "ColPath"

    $grpOpts.Text = Tr "GrpOpts"
    $lblTid.Text = Tr "LblTid"
    $chkSkipPreview.Text = Tr "SkipPreview"
    $chkForce.Text = Tr "Force"
    $chkReset.Text = Tr "Reset"
    $lblStartSlot.Text = Tr "LblStartSlot"
    $lblMaxSlotMB.Text = Tr "LblMaxSlotMB"
    $lblStartUid.Text = Tr "LblStartUid"
    $lblMaxUid.Text = Tr "LblMaxUid"
    $lblParallel.Text = Tr "LblParallel"
    $chkSkipDuplicates.Text = Tr "SkipDuplicates"
    $chkExcludeNonStd.Text = Tr "ExcludeNonStd"
    $lblNote.Text = Tr "Note"

    $btnRun.Text = Tr "BtnRun"
    $btnStop.Text = Tr "BtnStop"
    $btnOpenOut.Text = Tr "BtnOpenOut"
    $btnOpenCache.Text = Tr "BtnOpenCache"
    if (-not $script:runner.IsRunning -and ($lblStatus.Text -in @("待機中", "Idle"))) {
        $lblStatus.Text = Tr "StatusIdle"
    }
    Update-CountLabel
}

function Test-ExcludedGuiSong([string]$path, [string]$genre) {
    $src = $rowSource.Input.Text.Trim().TrimEnd([char]'\', [char]'/')
    $relDir = ""
    if (-not [string]::IsNullOrWhiteSpace($src) -and $path.StartsWith($src, [System.StringComparison]::OrdinalIgnoreCase)) {
        $rel = $path.Substring($src.Length).TrimStart([char]'\', [char]'/')
        $relDir = [System.IO.Path]::GetDirectoryName($rel)
        if ($null -eq $relDir) { $relDir = "" }
    }
    $target = if ([string]::IsNullOrEmpty($relDir)) { $genre } else { "$relDir/$genre" }
    return ($target -match '(?i)(taiko\s*tower|live\s*festival|道場|段位|dan-?i|dojo|tower)')
}

function Sync-GenreCheckStates {
    if ($script:genreBoxes.Count -eq 0) { return }
    $script:isUpdatingGenres = $true
    foreach ($cb in $script:genreBoxes) {
        $paths = $script:genrePaths[[string]$cb.Tag]
        $tot = if ($null -ne $paths) { $paths.Count } else { 0 }
        $chk = 0
        if ($null -ne $paths) {
            foreach ($p in $paths) { if ($script:checkedPaths.Contains($p)) { $chk++ } }
        }
        if ($tot -eq 0 -or $chk -eq 0) {
            $cb.CheckState = [System.Windows.Forms.CheckState]::Unchecked
        } elseif ($chk -eq $tot) {
            $cb.CheckState = [System.Windows.Forms.CheckState]::Checked
        } else {
            $cb.CheckState = [System.Windows.Forms.CheckState]::Indeterminate
        }
        $script:genrePrevState[$cb] = $cb.CheckState
    }
    $script:isUpdatingGenres = $false
}

function Rebuild-GenreCheckBoxes {
    $excludeNonStd = $chkExcludeNonStd.Checked
    $counts = @{}
    $groups = @{}
    foreach ($song in $script:allSongs) {
        if ($excludeNonStd -and $song.Excluded) { continue }
        $g = $song.TopGenre
        if (-not $counts.ContainsKey($g)) { $counts[$g] = 0; $groups[$g] = New-Object System.Collections.Generic.List[string] }
        $counts[$g]++
        [void]$groups[$g].Add($song.Path)
    }
    $script:genrePaths = @{}
    $script:genrePrevState.Clear()
    foreach ($g in $counts.Keys) { $script:genrePaths[$g] = $groups[$g].ToArray() }
    if ($null -ne $script:genreTip) { $script:genreTip.Dispose() }
    $script:genreTip = New-Object System.Windows.Forms.ToolTip
    $pnlGenres.SuspendLayout()
    foreach ($cb in $script:genreBoxes) { $cb.Dispose() }
    $pnlGenres.Controls.Clear()
    $boxList = New-Object System.Collections.Generic.List[object]
    foreach ($g in ($counts.Keys | Sort-Object)) {
        $cb = New-Object System.Windows.Forms.CheckBox
        $cb.Text = "$g ($($counts[$g]))"
        $cb.Tag = $g
        $cb.AutoSize = $false
        $cb.Size = New-Object System.Drawing.Size(160, 20)
        $cb.AutoEllipsis = $true
        $cb.ThreeState = $true
        $cb.Margin = New-Object System.Windows.Forms.Padding(4, 2, 10, 2)
        $script:genreTip.SetToolTip($cb, "$g ($($counts[$g]))")
        $cb.Add_Click({
            param($sender, $e)
            if ($script:isUpdatingGenres) { return }
            $paths = $script:genrePaths[[string]$sender.Tag]
            if ($null -eq $paths) { return }
            $prev = $script:genrePrevState[$sender]
            $select = if ($prev -eq [System.Windows.Forms.CheckState]::Indeterminate) { $true } else { $sender.CheckState -ne [System.Windows.Forms.CheckState]::Unchecked }
            $script:isUpdatingList = $true
            $lvSongs.BeginUpdate()
            try {
                foreach ($p in $paths) {
                    if ($select) { [void]$script:checkedPaths.Add($p) } else { [void]$script:checkedPaths.Remove($p) }
                    $item = $script:itemByPath[$p]
                    if ($null -ne $item) { $item.Checked = $select }
                }
            } finally {
                $lvSongs.EndUpdate()
                $script:isUpdatingList = $false
            }
            Update-CountLabel
            Sync-GenreCheckStates
        })
        [void]$pnlGenres.Controls.Add($cb)
        $boxList.Add($cb)
    }
    $pnlGenres.ResumeLayout()
    $script:genreBoxes = $boxList.ToArray()
    Sync-GenreCheckStates
}

function Refresh-ListView {
    $q = $txtSearch.Text.Trim()
    $excludeNonStd = $chkExcludeNonStd.Checked
    $script:isUpdatingList = $true
    $lvSongs.BeginUpdate()
    $lvSongs.Items.Clear()
    $script:itemByPath.Clear()
    foreach ($song in $script:allSongs) {
        if ($excludeNonStd -and $song.Excluded) {
            [void]$script:checkedPaths.Remove($song.Path)
            continue
        }
        if (-not [string]::IsNullOrEmpty($q)) {
            if (($song.Title -notlike "*$q*") -and ($song.Name -notlike "*$q*") -and ($song.Genre -notlike "*$q*") -and ($song.Path -notlike "*$q*")) {
                continue
            }
        }
        $lvi = New-Object System.Windows.Forms.ListViewItem($song.Title)
        [void]$lvi.SubItems.Add($song.Genre)
        [void]$lvi.SubItems.Add($song.Path)
        $lvi.Tag = $song.Path
        $lvi.Checked = $script:checkedPaths.Contains($song.Path)
        [void]$lvSongs.Items.Add($lvi)
        $script:itemByPath[$song.Path] = $lvi
    }
    $lvSongs.EndUpdate()
    $script:isUpdatingList = $false
    Update-CountLabel
    Sync-GenreCheckStates
}

function Load-TjaList {
    $src = $rowSource.Input.Text.Trim()
    if (-not (Test-Path $src)) {
        $script:allSongs = @()
        Rebuild-GenreCheckBoxes
        Refresh-ListView
        Append-Log "[WARN] TJA folder not found: $src"
        return
    }
    $files = Get-ChildItem -Path $src -Filter "*.tja" -Recurse | Where-Object {
        $_.FullName -notmatch '[\\/]\.cache[\\/]' -and $_.FullName -notmatch '[\\/]ESE_clone[\\/]'
    }
    $pathArr = [string[]]@($files | ForEach-Object { $_.FullName })
    $titleMap = [TaikoSwitch.TjaQuickMetaReader]::ReadQuickTitles($pathArr)
    $list = New-Object System.Collections.Generic.List[object]
    foreach ($f in $files) {
        $parent = $f.Directory.Parent
        $genreName = if ($null -ne $parent) { $parent.Name } else { "" }
        $rel = [System.IO.Path]::GetRelativePath($src, $f.FullName)
        $parts = $rel -split '[\\/]'
        $topGenre = if ($parts.Count -gt 1) { $parts[0] } else { "(root)" }
        $dispTitle = if ($titleMap.ContainsKey($f.FullName)) { $titleMap[$f.FullName] } else { $f.BaseName }
        $excluded = Test-ExcludedGuiSong $f.FullName $genreName
        $list.Add([PSCustomObject]@{
            Title    = $dispTitle
            Name     = $f.BaseName
            Genre    = $genreName
            TopGenre = $topGenre
            Path     = $f.FullName
            Excluded = $excluded
        })
    }
    $script:allSongs = $list.ToArray()
    Rebuild-GenreCheckBoxes
    Refresh-ListView
    Append-Log ((Tr "LogLoaded") -f $script:allSongs.Count)
}

$lvSongs.Add_ItemChecked({
    param($sender, $e)
    if ($script:isUpdatingList) { return }
    $path = [string]$e.Item.Tag
    if ($e.Item.Checked) {
        [void]$script:checkedPaths.Add($path)
    } else {
        [void]$script:checkedPaths.Remove($path)
    }
    Update-CountLabel
    Sync-GenreCheckStates
})

$txtSearch.Add_TextChanged({ Refresh-ListView })
$chkExcludeNonStd.Add_CheckedChanged({ Rebuild-GenreCheckBoxes; Refresh-ListView })
$cmbLang.Add_SelectedIndexChanged({
    $code = if ($cmbLang.SelectedIndex -eq 1) { "en" } else { "ja" }
    Apply-Language $code
})
$btnReload.Add_Click({ Load-TjaList })

$btnCheckAll.Add_Click({
    $script:isUpdatingList = $true
    $lvSongs.BeginUpdate()
    foreach ($item in $lvSongs.Items) {
        $item.Checked = $true
        [void]$script:checkedPaths.Add([string]$item.Tag)
    }
    $lvSongs.EndUpdate()
    $script:isUpdatingList = $false
    Update-CountLabel
    Sync-GenreCheckStates
})

$btnUncheckAll.Add_Click({
    $script:isUpdatingList = $true
    $lvSongs.BeginUpdate()
    foreach ($item in $lvSongs.Items) {
        $item.Checked = $false
    }
    $lvSongs.EndUpdate()
    $script:checkedPaths.Clear()
    $script:isUpdatingList = $false
    Update-CountLabel
    Sync-GenreCheckStates
})

$btnSelectUnconverted.Add_Click({
    if ($null -eq $murmurHashMethod) {
        Append-Log "[WARN] MurmurHash2が取得できないため、未変換判定をスキップします。"
        return
    }
    $outRoot = $rowOutput.Input.Text.Trim()
    $tid = Get-SelectedTitleId
    $miPath = Join-Path $outRoot "atmosphere\contents\$tid\romfs\Data\StreamingAssets\assetbundlestreamingassets\readassets\musicdata.unity3d"
    $idToUid = @{}
    if (Test-Path $miPath) {
        try {
            $miJson = [TaikoSwitch.UnityFsHelper]::ExtractFirstTextAssetUtf8($miPath)
            $miRoot = [System.Text.Json.Nodes.JsonNode]::Parse($miJson).AsObject()
            foreach ($it in $miRoot["items"].AsArray()) {
                $idToUid[[string]$it["id"].GetValue[string]()] = [int]$it["uniqueId"].GetValue[int]()
            }
        } catch {
            Append-Log "[WARN] musicdata.unity3d の読み込みに失敗: $_"
        }
    }

    $cacheSet = New-Object "System.Collections.Generic.HashSet[string]" ([System.StringComparer]::OrdinalIgnoreCase)
    $cacheRoot = Join-Path $outRoot "Cache Data"
    if (Test-Path $cacheRoot) {
        Get-ChildItem -LiteralPath $cacheRoot -Directory -Filter "SDCache.*" -ErrorAction SilentlyContinue | ForEach-Object {
            Get-ChildItem -LiteralPath $_.FullName -File | ForEach-Object {
                [void]$cacheSet.Add($_.Name)
            }
        }
    }

    $script:checkedPaths.Clear()
    $excludeNonStd = $chkExcludeNonStd.Checked
    $targetPaths = [string[]]@($script:allSongs | Where-Object { -not ($excludeNonStd -and $_.Excluded) } | ForEach-Object { $_.Path })
    $songIdMap = [TaikoSwitch.TjaQuickMetaReader]::ComputeSongIdsParallel($targetPaths, $murmurHashMethod)
    foreach ($p in $targetPaths) {
        $isConverted = $false
        $songId = $null
        if ($songIdMap.TryGetValue($p, [ref]$songId) -and $idToUid.ContainsKey($songId)) {
            $bundleName = "{0:0000}_swtaiko_001" -f $idToUid[$songId]
            if ($cacheSet.Contains($bundleName)) {
                $isConverted = $true
            }
        }
        if (-not $isConverted) {
            [void]$script:checkedPaths.Add($p)
        }
    }
    Refresh-ListView
    Append-Log ((Tr "LogUnconv") -f $script:checkedPaths.Count)
})

$btnOpenOut.Add_Click({
    $p = $rowOutput.Input.Text.Trim()
    if (-not (Test-Path $p)) { $p = Split-Path -Parent $p }
    if (Test-Path $p) {
        Start-Process explorer.exe -ArgumentList "`"$p`""
    } else {
        [System.Windows.Forms.MessageBox]::Show(((Tr "NoOutDir") -f $p), (Tr "InfoTitle"), "OK", "Information") | Out-Null
    }
})

$btnOpenCache.Add_Click({
    $p = Join-Path $rowOutput.Input.Text.Trim() "Cache Data"
    if (Test-Path $p) {
        Start-Process explorer.exe -ArgumentList "`"$p`""
    } else {
        [System.Windows.Forms.MessageBox]::Show(((Tr "NoCacheDir") -f $p), (Tr "InfoTitle"), "OK", "Information") | Out-Null
    }
})

# --- Process Execution Timer ---
$timer = New-Object System.Windows.Forms.Timer
$timer.Interval = 100
$timer.Add_Tick({
    $line = $null
    while ($script:runner.Lines.TryDequeue([ref]$line)) {
        if ($line -match '^PROGRESS:(\d+)/(\d+)$') {
            $cur = [int]$Matches[1]
            $tot = [int]$Matches[2]
            if ($tot -gt 0) {
                $progressBar.Maximum = $tot
                $progressBar.Value = [Math]::Min($cur, $tot)
                $lblStatus.Text = "$cur / $tot $(Tr 'StatusSongs')"
            }
        } else {
            Append-Log $line
        }
    }
    if (-not $script:runner.IsRunning) {
        $timer.Stop()
        $btnRun.Enabled = $true
        $btnStop.Enabled = $false
        $code = $script:runner.ExitCode
        if ($code -eq 0) {
            $lblStatus.Text = Tr "StatusDone"
            Append-Log (Tr "LogDoneOk")
        } else {
            $lblStatus.Text = "$(Tr 'StatusDone') (Code: $code)"
            Append-Log ((Tr "LogDoneCode") -f $code)
        }
    }
})

$btnRun.Add_Click({
    if ($script:checkedPaths.Count -eq 0) {
        [System.Windows.Forms.MessageBox]::Show((Tr "WarnNoSong"), (Tr "ConfirmTitle"), "OK", "Warning") | Out-Null
        return
    }
    $utf8NoBom = [System.Text.UTF8Encoding]::new($false)
    [System.IO.File]::WriteAllLines($script:selectedTmpFile, [string[]]$script:checkedPaths, $utf8NoBom)

    $pwshExe = (Get-Command pwsh.exe -ErrorAction SilentlyContinue).Source
    if ([string]::IsNullOrWhiteSpace($pwshExe)) {
        $pwshExe = (Get-Command powershell.exe).Source
    }

    function Quote-WinArg([string]$val) {
        return '"' + ($val -replace '(\\*)"', '$1$1\"' -replace '(\\+)$', '$1$1') + '"'
    }

    $tid = Get-SelectedTitleId
    $argsList = @(
        "-NoProfile",
        "-ExecutionPolicy", "Bypass",
        "-File", (Quote-WinArg $converterScript),
        "-SourceDir", (Quote-WinArg $rowSource.Input.Text.Trim()),
        "-OutputDir", (Quote-WinArg $rowOutput.Input.Text.Trim()),
        "-TitleId", (Quote-WinArg $tid),
        "-StartUniqueId", "$($numStartUid.Value)",
        "-MaxUniqueId", "$($numMaxUid.Value)",
        "-StartCacheSlot", "$($numStartSlot.Value)",
        "-MaxSlotMB", "$($numMaxSlotMB.Value)",
        "-MaxParallel", "$($numParallel.Value)",
        "-TjaListFile", (Quote-WinArg $script:selectedTmpFile)
    )
    $baseTxt = $rowBase.Input.Text.Trim()
    if (-not [string]::IsNullOrWhiteSpace($baseTxt)) {
        $argsList += @("-BaseReadAssetsDir", (Quote-WinArg $baseTxt))
    }
    if ($chkSkipPreview.Checked) { $argsList += "-SkipPreviewAudio" }
    if (-not $chkSkipDuplicates.Checked) { $argsList += "-AllowDuplicates" }
    if (-not $chkExcludeNonStd.Checked) { $argsList += "-IncludeNonStandard" }
    if ($chkForce.Checked) { $argsList += "-Force" }
    if ($chkReset.Checked) { $argsList += "-Reset" }
    $sd = $rowSD.Input.Text.Trim()
    if (-not [string]::IsNullOrWhiteSpace($sd)) {
        $argsList += @("-SyncToSD", (Quote-WinArg $sd))
    }

    $txtLog.Clear()
    $progressBar.Value = 0
    $progressBar.Maximum = [Math]::Max(1, $script:checkedPaths.Count)
    $lblStatus.Text = Tr "StatusStarting"
    $btnRun.Enabled = $false
    $btnStop.Enabled = $true

    $script:runner.Start($pwshExe, ($argsList -join " "), $scriptDir)
    $timer.Start()
})

$btnStop.Add_Click({
    $script:runner.Kill()
    Append-Log (Tr "LogStopped")
})

$form.Add_FormClosing({
    $timer.Stop()
    $script:runner.Kill()
})

$form.Add_Shown({
    Apply-Language $script:currentLang
    Load-TjaList
    if ($TestMode) {
        $sampleTitle = if ($lvSongs.Items.Count -gt 0) { $lvSongs.Items[0].Text } else { "" }
        Apply-Language "en"
        $enTitle = $form.Text
        $enBtnRun = $btnRun.Text
        [Console]::WriteLine("TESTMODE_OK: Loaded=$($script:allSongs.Count), ListViewItems=$($lvSongs.Items.Count), SkipPreview=$($chkSkipPreview.Checked), SampleTitle='$sampleTitle', EnFormTitle='$enTitle', EnRun='$enBtnRun'")
        $form.Close()
    }
})

[void]$form.ShowDialog()
