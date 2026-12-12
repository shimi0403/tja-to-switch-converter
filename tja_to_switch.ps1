param(
    [string]$SourceDir = "",
    [string]$BaseReadAssetsDir = "",
    [string]$OutputDir = "",
    [string]$TitleId = "0100BCA0135A0000",
    [ValidateSet('JP62', 'JP7', 'US7', 'ASIA62')]
    [string]$GameVersion = 'JP62',
    [int]$StartUniqueId = 0,
    [int]$MaxUniqueId = 9999,
    [int]$StartCacheSlot = 1,
    [int]$MaxSlotMB = 3800,
    [int]$MaxParallel = 0,
    [string]$PackName = "shimix",
    [string]$CreditName = "shimi",
    [string]$DlcKey = "HkX8sA53LnJi",
    [string]$Filter = "",
    [int]$Limit = 0,
    [string]$TjaListFile = "",
    [switch]$Reset,
    [switch]$Force,
    [switch]$SkipPreviewAudio,
    [switch]$AllowDuplicates,
    [switch]$IncludeNonStandard,
    [Alias("KeepShinUltramix")]
    [switch]$KeepExternalSongs,
    [switch]$FastMode,
    [switch]$Skip2PFumen,
    [switch]$SkipPracticeCsv,
    [string]$SyncToSD = ""
)

[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

if ($FastMode) {
    $SkipPreviewAudio = $true
}

$ErrorActionPreference = "Stop"
$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$customBaseDirName = switch ($GameVersion) {
    'JP7'    { "switch_base_readassets_jp7" }
    'US7'    { "switch_base_readassets_us7" }
    'ASIA62' { "switch_base_readassets_asia62" }
    default  { "switch_base_readassets" }
}
$gameRoot = Split-Path -Parent $scriptDir
for ($up = 0; $up -lt 4; $up++) {
    if ((Test-Path (Join-Path $gameRoot "TekaSongs")) -and (Test-Path (Join-Path $gameRoot "BepInEx"))) { break }
    $gameRoot = Split-Path -Parent $gameRoot
}

if ($StartCacheSlot -lt 1 -or $StartCacheSlot -gt 98) {
    throw "StartCacheSlot must be between 1 and 98 (got $StartCacheSlot)."
}

$swTotal = [System.Diagnostics.Stopwatch]::StartNew()
if ($MaxParallel -le 0) {
    $MaxParallel = [Math]::Max(1, [Math]::Min([Environment]::ProcessorCount, 12))
}

function Resolve-BaseReadAssetsDir([string]$candidate) {
    $searchList = [System.Collections.Generic.List[string]]::new()
    if (-not [string]::IsNullOrWhiteSpace($candidate)) {
        $searchList.Add($candidate.Trim())
    }
    $customBase = Join-Path $scriptDir $customBaseDirName
    if (Test-Path $customBase) { $searchList.Add($customBase) }
    if ($GameVersion -eq 'JP62') {
        $legacyBase = Join-Path $scriptDir "switch_base_readassets"
        if ($legacyBase -ne $customBase -and (Test-Path $legacyBase)) { $searchList.Add($legacyBase) }
        $desktopShin = Join-Path ([Environment]::GetFolderPath("Desktop")) "ShinUltramix-v8"
        if (Test-Path $desktopShin) { $searchList.Add($desktopShin) }
    }

    foreach ($p in $searchList) {
        if (-not (Test-Path $p)) { continue }
        if (Test-Path (Join-Path $p "musicdata.unity3d")) {
            if (-not [string]::IsNullOrWhiteSpace($candidate) -and ($p -ne $candidate.Trim())) {
                Write-Warning "musicdata.unity3d was not found in '$candidate'; falling back to '$p'."
            }
            return $p
        }
        $found = Get-ChildItem -LiteralPath $p -Filter "musicdata.unity3d" -Recurse -File -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($null -ne $found) {
            if (-not [string]::IsNullOrWhiteSpace($candidate) -and ($found.DirectoryName -ne $candidate.Trim()) -and ($p -ne $candidate.Trim())) {
                Write-Warning "musicdata.unity3d was not found in '$candidate'; falling back to '$($found.DirectoryName)'."
            }
            return $found.DirectoryName
        }
    }
    if ($GameVersion -ne 'JP62') {
        throw "$GameVersion base ReadAssets not found. Place $GameVersion readassets in '$customBaseDirName' folder next to this script, or specify -BaseReadAssetsDir."
    }
    throw "Base ReadAssets directory containing musicdata.unity3d was not found. Specify -BaseReadAssetsDir pointing to a readassets folder."
}

if ([string]::IsNullOrWhiteSpace($SourceDir)) {
    $SourceDir = Join-Path $gameRoot "TekaSongs\TJAsongs"
}
$BaseReadAssetsDir = Resolve-BaseReadAssetsDir $BaseReadAssetsDir
if ([string]::IsNullOrWhiteSpace($OutputDir)) {
    $OutputDir = Join-Path $scriptDir "switch_output"
}

Write-Host "=== $PackName Converter (Standalone Parallel Cache Mode / x$MaxParallel) - By $CreditName ===" -ForegroundColor Cyan
Write-Host "Source TJA Dir     : $SourceDir"
Write-Host "Base ReadAssets Dir: $BaseReadAssetsDir"
Write-Host "Output Root Dir    : $OutputDir"
Write-Host "Title ID           : $TitleId"
Write-Host ("Cache Slots        : SDCache.{0:0000}.. (Max {1} MB/slot)" -f $StartCacheSlot, $MaxSlotMB)

# 1. Load assemblies (UnityFsHelper + BepInEx + RF.TekaTeka)
Add-Type -Path (Join-Path $scriptDir "UnityFsHelper.cs")

$pluginDir = Join-Path $gameRoot "BepInEx\plugins\RF.TekaTeka"
$bepCore = Join-Path $gameRoot "BepInEx\core"
$interopDir = Join-Path $gameRoot "BepInEx\interop"

foreach ($d in @($bepCore, $interopDir, $pluginDir)) {
    if (Test-Path $d) {
        Get-ChildItem $d -Filter "*.dll" | ForEach-Object {
            try { [System.Reflection.Assembly]::LoadFrom($_.FullName) | Out-Null } catch {}
        }
    }
}

[System.Text.Encoding]::RegisterProvider([System.Text.CodePagesEncodingProvider]::Instance)

$tja2fumenAsm = [System.Reflection.Assembly]::LoadFrom((Join-Path $pluginDir "tja2fumen.dll"))
$costura = $tja2fumenAsm.GetType("Costura.AssemblyLoader")
if ($null -ne $costura) {
    $costura.GetMethod("Attach", [System.Reflection.BindingFlags]::Public -bor [System.Reflection.BindingFlags]::NonPublic -bor [System.Reflection.BindingFlags]::Static).Invoke($null, @())
}
$tekaAsm = [System.Reflection.Assembly]::LoadFrom((Join-Path $pluginDir "RF.TekaTeka.dll"))
$sonicAsm = [System.Reflection.Assembly]::LoadFrom((Join-Path $pluginDir "SonicAudioLib.dll"))
$tjaSongInfoType = $tekaAsm.GetType("TekaTeka.Utils.TjaSongInfo")
$fromFileMethod = $tjaSongInfoType.GetMethod("FromFile", [System.Reflection.BindingFlags]::Public -bor [System.Reflection.BindingFlags]::Static)
$convCtx = [TaikoSwitch.ConverterReflectContext]::Initialize($tja2fumenAsm, $tekaAsm, $sonicAsm)

function Strip-RichTextTags([string]$text) {
    if ([string]::IsNullOrEmpty($text)) { return "" }
    return ($text -replace '</?(?:font|color|size|b|i|u|s|mark|mspace)(?:=[^>]*)?>', '').Trim()
}

function Normalize-SongTitle([string]$text) {
    $clean = Strip-RichTextTags $text
    if ([string]::IsNullOrEmpty($clean)) { return "" }
    return (($clean.Normalize([System.Text.NormalizationForm]::FormKC).ToLowerInvariant()) -replace '\s+', '')
}

function Resolve-FontType([string]$text, [int]$nonAsciiFontType) {
    if ([string]::IsNullOrEmpty($text)) { return 0 }
    if ($text -match '^[\x00-\x7F]*$') { return 3 }
    return $nonAsciiFontType
}

function Upsert-JsonItem([System.Text.Json.Nodes.JsonArray]$arr, [System.Collections.Generic.Dictionary[string, int]]$indexMap, [string]$key, [System.Text.Json.Nodes.JsonObject]$obj) {
    if ($indexMap.ContainsKey($key)) {
        $idx = $indexMap[$key]
        $arr[$idx] = $obj
    } else {
        $indexMap[$key] = $arr.Count
        $arr.Add($obj)
    }
}

function Decrypt-SteamReadAssetUtf8([string]$binPath) {
    $name = [System.IO.Path]::GetFileNameWithoutExtension($binPath)
    $pw = [System.Text.Encoding]::UTF8.GetBytes("VR32JhGV34nauGMLbNFHvPc5XqAkwjiB_$name")
    $salt = [System.Text.Encoding]::UTF8.GetBytes("WQ3hcptFS4XkpugCn3fWA3qcPzSbY6fm_$name")
    $key = [System.Security.Cryptography.Rfc2898DeriveBytes]::Pbkdf2($pw, $salt, 7849, [System.Security.Cryptography.HashAlgorithmName]::SHA256, 32)
    $iv = [System.Security.Cryptography.Rfc2898DeriveBytes]::Pbkdf2($pw, $salt, 5438, [System.Security.Cryptography.HashAlgorithmName]::SHA256, 16)
    $aes = [System.Security.Cryptography.Aes]::Create()
    $aes.Mode = [System.Security.Cryptography.CipherMode]::CBC
    $aes.Padding = [System.Security.Cryptography.PaddingMode]::PKCS7
    $aes.Key = $key
    $aes.IV = $iv
    $raw = [System.IO.File]::ReadAllBytes($binPath)
    $dec = $aes.CreateDecryptor().TransformFinalBlock($raw, 0, $raw.Length)
    $aes.Dispose()
    $ms = [System.IO.MemoryStream]::new($dec)
    $gz = [System.IO.Compression.GZipStream]::new($ms, [System.IO.Compression.CompressionMode]::Decompress)
    $out = [System.IO.MemoryStream]::new()
    $gz.CopyTo($out)
    $gz.Dispose(); $ms.Dispose()
    return [System.Text.Encoding]::UTF8.GetString($out.ToArray())
}

function Convert-SteamFontType([int]$st) {
    switch ($st) {
        0 { return 0 }
        1 { return 3 }
        2 { return 1 }
        3 { return 4 }
        4 { return 2 }
        default { return 0 }
    }
}

# 2. Prepare Switch directory layout
$outRomfsSa = Join-Path $OutputDir "atmosphere\contents\$TitleId\romfs\Data\StreamingAssets"
$outReadAssetsDir = Join-Path $outRomfsSa "assetbundlestreamingassets\readassets"
$outPresongDir = Join-Path $outRomfsSa "Sound\presong"
$outCacheRoot = Join-Path $OutputDir "Cache Data"

foreach ($dir in @($outReadAssetsDir, $outPresongDir, $outCacheRoot)) {
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
}

# Copy untouched base bundles (acc, doncos, nameplatedata, etc.) if missing
$managedBundles = @("musicdata.unity3d", "songdata.unity3d", "worddata.unity3d", "initialpossessiondata.unity3d")
Get-ChildItem -LiteralPath $BaseReadAssetsDir -Filter "*.unity3d" -File | ForEach-Object {
    if ($managedBundles -notcontains $_.Name) {
        $dst = Join-Path $outReadAssetsDir $_.Name
        if ($Reset -or -not (Test-Path $dst)) {
            Copy-Item -LiteralPath $_.FullName -Destination $dst -Force
        }
    }
}

$useExistingOut = (-not $Reset)
foreach ($mb in $managedBundles) {
    if (-not (Test-Path (Join-Path $outReadAssetsDir $mb))) {
        $useExistingOut = $false
        break
    }
}
$loadDir = if ($useExistingOut) { $outReadAssetsDir } else { $BaseReadAssetsDir }
Write-Host ("Loading metadata bundles from: {0} ({1})" -f $loadDir, $(if ($useExistingOut) { "incremental" } else { "base" }))

$baseMusicBundle = [TaikoSwitch.UnityFsHelper]::ReadBundle((Join-Path $loadDir "musicdata.unity3d"))
$typeBlob49 = $baseMusicBundle.TypeBlobs[49]
$typeBlob142 = $baseMusicBundle.TypeBlobs[142]

$miRoot = [System.Text.Json.Nodes.JsonNode]::Parse([TaikoSwitch.UnityFsHelper]::ExtractFirstTextAssetUtf8((Join-Path $loadDir "musicdata.unity3d"))).AsObject()
$miItems = $miRoot["items"].AsArray()

$sdRoot = [System.Text.Json.Nodes.JsonNode]::Parse([TaikoSwitch.UnityFsHelper]::ExtractFirstTextAssetUtf8((Join-Path $loadDir "songdata.unity3d"))).AsObject()
$sdItems = $sdRoot["items"].AsArray()

$wdRoot = [System.Text.Json.Nodes.JsonNode]::Parse([TaikoSwitch.UnityFsHelper]::ExtractFirstTextAssetUtf8((Join-Path $loadDir "worddata.unity3d"))).AsObject()
$wdItems = $wdRoot["items"].AsArray()

$ipRoot = [System.Text.Json.Nodes.JsonNode]::Parse([TaikoSwitch.UnityFsHelper]::ExtractFirstTextAssetUtf8((Join-Path $loadDir "initialpossessiondata.unity3d"))).AsObject()
$ipItems = $ipRoot["items"].AsArray()

# Standalone mode: strip external cache songs (HasInPackage == "2" and not tja*) to stay 100% independent
if (-not $KeepExternalSongs) {
    $removedIds = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::Ordinal)
    $removedUids = [System.Collections.Generic.HashSet[int]]::new()
    for ($i = 0; $i -lt $sdItems.Count; $i++) {
        $sObj = $sdItems[$i]
        $sid = [string]$sObj["id"].GetValue[string]()
        $pkg = [string]$sObj["HasInPackage"].GetValue[string]()
        if ($pkg -eq "2" -and ($sid -notlike "tja*")) {
            [void]$removedIds.Add($sid)
            [void]$removedUids.Add([int]$sObj["uniqueId"].GetValue[int]())
        }
    }

    if ($removedIds.Count -gt 0) {
        $keptMi = [System.Collections.Generic.List[System.Text.Json.Nodes.JsonNode]]::new()
        for ($i = 0; $i -lt $miItems.Count; $i++) {
            $sid = [string]$miItems[$i]["id"].GetValue[string]()
            if (-not $removedIds.Contains($sid)) { $keptMi.Add($miItems[$i]) }
        }
        $miItems.Clear()
        foreach ($n in $keptMi) { [void]$miItems.Add($n) }

        $keptSd = [System.Collections.Generic.List[System.Text.Json.Nodes.JsonNode]]::new()
        for ($i = 0; $i -lt $sdItems.Count; $i++) {
            $sid = [string]$sdItems[$i]["id"].GetValue[string]()
            if (-not $removedIds.Contains($sid)) { $keptSd.Add($sdItems[$i]) }
        }
        $sdItems.Clear()
        foreach ($n in $keptSd) { [void]$sdItems.Add($n) }

        $keptWd = [System.Collections.Generic.List[System.Text.Json.Nodes.JsonNode]]::new()
        for ($i = 0; $i -lt $wdItems.Count; $i++) {
            $wk = [string]$wdItems[$i]["key"].GetValue[string]()
            $drop = $false
            if ($wk -match '^song_(?:sub_|detail_)?(.+)$') {
                if ($removedIds.Contains($Matches[1])) { $drop = $true }
            }
            if (-not $drop) { $keptWd.Add($wdItems[$i]) }
        }
        $wdItems.Clear()
        foreach ($n in $keptWd) { [void]$wdItems.Add($n) }

        $keptIp = [System.Collections.Generic.List[System.Text.Json.Nodes.JsonNode]]::new()
        for ($i = 0; $i -lt $ipItems.Count; $i++) {
            $it = $ipItems[$i]
            $drop = ([int]$it["Type"].GetValue[int]() -eq 4) -and $removedUids.Contains([int]$it["Id"].GetValue[int]())
            if (-not $drop) { $keptIp.Add($it) }
        }
        $ipItems.Clear()
        foreach ($n in $keptIp) { [void]$ipItems.Add($n) }
    }
    Write-Host ("Standalone mode: stripped {0} external cache song(s), kept {1} base song(s)." -f $removedIds.Count, $miItems.Count) -ForegroundColor Cyan
}

$usedUniqueIds = [System.Collections.Generic.HashSet[int]]::new()
$miIdToIdx = [System.Collections.Generic.Dictionary[string, int]]::new([System.StringComparer]::Ordinal)
for ($i = 0; $i -lt $miItems.Count; $i++) {
    $it = $miItems[$i]
    $uidVal = [int]$it["uniqueId"].GetValue[int]()
    $idVal = [string]$it["id"].GetValue[string]()
    [void]$usedUniqueIds.Add($uidVal)
    $miIdToIdx[$idVal] = $i
}

$sdIdToIdx = [System.Collections.Generic.Dictionary[string, int]]::new([System.StringComparer]::Ordinal)
for ($i = 0; $i -lt $sdItems.Count; $i++) {
    $idVal = [string]$sdItems[$i]["id"].GetValue[string]()
    $sdIdToIdx[$idVal] = $i
}

$wdKeyToIdx = [System.Collections.Generic.Dictionary[string, int]]::new([System.StringComparer]::Ordinal)
for ($i = 0; $i -lt $wdItems.Count; $i++) {
    $kVal = [string]$wdItems[$i]["key"].GetValue[string]()
    $wdKeyToIdx[$kVal] = $i
}

# Check whether search UI keys already exist before auto-merging from Steam ReadAssets
$hadSearchKeys = $wdKeyToIdx.ContainsKey("category_search") -and $wdKeyToIdx.ContainsKey("search_panel_input")

# Merge missing UI / search keys from Steam newwordlist.bin and keyWord from Steam musicinfo.bin
$steamReadAssetsDir = Join-Path $gameRoot "Taiko no Tatsujin Rhythm Festival_Data\StreamingAssets\ReadAssets"
$steamWordPath = Join-Path $steamReadAssetsDir "newwordlist.bin"
if ((-not $hadSearchKeys) -and (Test-Path $steamWordPath)) {
    try {
        $steamWlItems = ([System.Text.Json.Nodes.JsonNode]::Parse((Decrypt-SteamReadAssetUtf8 $steamWordPath)).AsObject())["items"].AsArray()
        $addedUiKeys = 0
        for ($i = 0; $i -lt $steamWlItems.Count; $i++) {
            $sw = $steamWlItems[$i]
            $k = [string]$sw["key"].GetValue[string]()
            if ([string]::IsNullOrEmpty($k) -or $k.StartsWith("song_", [System.StringComparison]::Ordinal) -or $wdKeyToIdx.ContainsKey($k)) {
                continue
            }
            $newWd = [System.Text.Json.Nodes.JsonObject]::new()
            $newWd["key"] = $k
            $newWd["japaneseText"] = ([string]$sw["jpText"].GetValue[string]()) -replace '</?font(?:=[^>]*)?>', ''
            $newWd["englishUsText"] = ([string]$sw["enText"].GetValue[string]()) -replace '</?font(?:=[^>]*)?>', ''
            $newWd["englishUsFontType"] = Convert-SteamFontType ([int]$sw["enFontType"].GetValue[int]())
            $newWd["frenchText"] = ([string]$sw["frText"].GetValue[string]()) -replace '</?font(?:=[^>]*)?>', ''
            $newWd["frenchFontType"] = Convert-SteamFontType ([int]$sw["frFontType"].GetValue[int]())
            $newWd["italianText"] = ([string]$sw["itText"].GetValue[string]()) -replace '</?font(?:=[^>]*)?>', ''
            $newWd["italianFontType"] = Convert-SteamFontType ([int]$sw["itFontType"].GetValue[int]())
            $newWd["germanText"] = ([string]$sw["deText"].GetValue[string]()) -replace '</?font(?:=[^>]*)?>', ''
            $newWd["germanFontType"] = Convert-SteamFontType ([int]$sw["deFontType"].GetValue[int]())
            $newWd["spanishText"] = ([string]$sw["esText"].GetValue[string]()) -replace '</?font(?:=[^>]*)?>', ''
            $newWd["spanishFontType"] = Convert-SteamFontType ([int]$sw["esFontType"].GetValue[int]())
            $newWd["chineseTText"] = ([string]$sw["tcText"].GetValue[string]()) -replace '</?font(?:=[^>]*)?>', ''
            $newWd["chineseTFontType"] = Convert-SteamFontType ([int]$sw["tcFontType"].GetValue[int]())
            $newWd["chineseSText"] = ([string]$sw["scText"].GetValue[string]()) -replace '</?font(?:=[^>]*)?>', ''
            $newWd["chineseSFontType"] = Convert-SteamFontType ([int]$sw["scFontType"].GetValue[int]())
            $newWd["koreanText"] = ([string]$sw["krText"].GetValue[string]()) -replace '</?font(?:=[^>]*)?>', ''
            $newWd["koreanFontType"] = Convert-SteamFontType ([int]$sw["krFontType"].GetValue[int]())
            $wdKeyToIdx[$k] = $wdItems.Count
            $wdItems.Add($newWd)
            $addedUiKeys++
        }
        Write-Host "Merged $addedUiKeys missing UI word entries from Steam ReadAssets (search UI enabled)." -ForegroundColor Cyan
    } catch {
        Write-Warning "Failed to merge Steam newwordlist.bin UI keys: $_"
    }
}

$steamKwMap = @{}
$steamMiPath = Join-Path $steamReadAssetsDir "musicinfo.bin"
if (Test-Path $steamMiPath) {
    try {
        $steamMiItems = ([System.Text.Json.Nodes.JsonNode]::Parse((Decrypt-SteamReadAssetUtf8 $steamMiPath)).AsObject())["items"].AsArray()
        for ($i = 0; $i -lt $steamMiItems.Count; $i++) {
            $sm = $steamMiItems[$i]
            $sid = [string]$sm["Id"].GetValue[string]()
            $kwNode = $sm["KeyWord"]
            $kw = if ($null -ne $kwNode) { [string]$kwNode.GetValue[string]() } else { "" }
            if (-not [string]::IsNullOrWhiteSpace($kw)) {
                $steamKwMap[$sid] = $kw
            }
        }
    } catch {}
}

# Strip legacy keyWord from musicdata (Switch v6.2.0 uses SongData.Param.KeyWord in songdata.unity3d)
$needSchemaRefresh = $false
for ($i = 0; $i -lt $miItems.Count; $i++) {
    $mObj = $miItems[$i].AsObject()
    if ($mObj.ContainsKey("keyWord")) {
        [void]$mObj.Remove("keyWord")
        $needSchemaRefresh = $true
    }
}

# Populate missing KeyWord on songdata items so Switch MusicSearchManager indexes them
for ($i = 0; $i -lt $sdItems.Count; $i++) {
    $sObj = $sdItems[$i].AsObject()
    $kwNode = $sObj["KeyWord"]
    if ($null -eq $kwNode -or [string]::IsNullOrWhiteSpace([string]$kwNode.GetValue[string]())) {
        if ($null -eq $kwNode) { $needSchemaRefresh = $true }
        $sid = [string]$sObj["id"].GetValue[string]()
        if ($steamKwMap.ContainsKey($sid)) {
            $sObj["KeyWord"] = $steamKwMap[$sid]
            $needSchemaRefresh = $true
        } elseif ($wdKeyToIdx.ContainsKey("song_$sid")) {
            $wObj = $wdItems[$wdKeyToIdx["song_$sid"]]
            $kwList = [System.Collections.Generic.List[string]]::new()
            foreach ($wk in @("song_$sid", "song_sub_$sid")) {
                if ($wdKeyToIdx.ContainsKey($wk)) {
                    $wo = $wdItems[$wdKeyToIdx[$wk]]
                    foreach ($fld in @("japaneseText", "englishUsText")) {
                        $fv = [string]$wo[$fld].GetValue[string]()
                        if (-not [string]::IsNullOrWhiteSpace($fv)) { $kwList.Add($fv) }
                    }
                }
            }
            $sObj["KeyWord"] = (($kwList | Select-Object -Unique) -join ",")
        } else {
            $sObj["KeyWord"] = ""
        }
    }
}

# Replace title screen credit string
$needBaseRefresh = (-not $hadSearchKeys) -or $needSchemaRefresh
if ($wdKeyToIdx.ContainsKey("title_version_number")) {
    $creditText = "Version : {0}`n$PackName`nBy $CreditName"
    $credObj = $wdItems[$wdKeyToIdx["title_version_number"]].AsObject()
    if ([string]$credObj["japaneseText"].GetValue[string]() -ne $creditText) {
        $needBaseRefresh = $true
    }
    $credObj["japaneseText"] = $creditText
    $credObj["englishUsText"] = $creditText
    $credObj["englishUsFontType"] = Resolve-FontType $creditText 3
    $credObj["frenchText"] = $creditText
    $credObj["frenchFontType"] = Resolve-FontType $creditText 3
    $credObj["italianText"] = $creditText
    $credObj["italianFontType"] = Resolve-FontType $creditText 3
    $credObj["germanText"] = $creditText
    $credObj["germanFontType"] = Resolve-FontType $creditText 3
    $credObj["spanishText"] = $creditText
    $credObj["spanishFontType"] = Resolve-FontType $creditText 3
    $credObj["chineseTText"] = $creditText
    $credObj["chineseTFontType"] = Resolve-FontType $creditText 1
    $credObj["chineseSText"] = $creditText
    $credObj["chineseSFontType"] = Resolve-FontType $creditText 4
    $credObj["koreanText"] = $creditText
    $credObj["koreanFontType"] = Resolve-FontType $creditText 2
}

$jsonOpts = [System.Text.Json.JsonSerializerOptions]::new()
$jsonOpts.Encoder = [System.Text.Encodings.Web.JavaScriptEncoder]::UnsafeRelaxedJsonEscaping
$utf8NoBom = [System.Text.UTF8Encoding]::new($false)

function Write-MetadataBundles([string]$targetDir) {
    $jobs = [System.Collections.Generic.List[TaikoSwitch.BundleWriteJob]]::new()
    foreach ($spec in @(
        @{ File = "musicdata.unity3d"; Name = "assetbundlestreamingassets/readassets/musicdata.unity3d"; Key = "assets/assetbundlestreamingassets/readassets/musicdata.bytes"; AssetName = "musicdata"; Root = $script:miRoot },
        @{ File = "songdata.unity3d"; Name = "assetbundlestreamingassets/readassets/songdata.unity3d"; Key = "assets/assetbundlestreamingassets/readassets/songdata.bytes"; AssetName = "songdata"; Root = $script:sdRoot },
        @{ File = "worddata.unity3d"; Name = "assetbundlestreamingassets/readassets/worddata.unity3d"; Key = "assets/assetbundlestreamingassets/readassets/worddata.bytes"; AssetName = "worddata"; Root = $script:wdRoot },
        @{ File = "initialpossessiondata.unity3d"; Name = "assetbundlestreamingassets/readassets/initialpossessiondata.unity3d"; Key = "assets/assetbundlestreamingassets/readassets/initialpossessiondata.bytes"; AssetName = "initialpossessiondata"; Root = $script:ipRoot }
    )) {
        $j = [TaikoSwitch.BundleWriteJob]::new()
        $j.OutPath = Join-Path $targetDir $spec.File
        $j.BundleName = $spec.Name
        $j.ContainerKey = $spec.Key
        $j.AssetName = $spec.AssetName
        $j.Data = $script:utf8NoBom.GetBytes($spec.Root.ToJsonString($script:jsonOpts))
        $jobs.Add($j)
    }
    [TaikoSwitch.ParallelSongConverter]::WriteBundlesParallel($jobs, $script:typeBlob49, $script:typeBlob142)
}

# Cache standalone base readassets into switch_base_readassets[_jp7]\ so future runs need zero external folders
$customBaseDir = Join-Path $scriptDir $customBaseDirName
if ((-not $useExistingOut) -and (-not $KeepExternalSongs) -and ($needBaseRefresh -or (-not (Test-Path (Join-Path $customBaseDir "musicdata.unity3d"))))) {
    try {
        New-Item -ItemType Directory -Force -Path $customBaseDir | Out-Null
        $normSrcBase = [System.IO.Path]::GetFullPath($BaseReadAssetsDir).TrimEnd('\', '/')
        $normDstBase = [System.IO.Path]::GetFullPath($customBaseDir).TrimEnd('\', '/')
        if (-not [string]::Equals($normSrcBase, $normDstBase, [System.StringComparison]::OrdinalIgnoreCase)) {
            Get-ChildItem -LiteralPath $BaseReadAssetsDir -Filter "*.unity3d" -File | ForEach-Object {
                if ($managedBundles -notcontains $_.Name) {
                    Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $customBaseDir $_.Name) -Force
                }
            }
        }
        Write-MetadataBundles $customBaseDir
        Write-Host "Saved clean standalone base readassets to: $customBaseDir" -ForegroundColor Cyan
    } catch {
        Write-Warning "Failed to cache standalone base readassets: $_"
    }
}

$possessedSongIds = [System.Collections.Generic.HashSet[int]]::new()
for ($i = 0; $i -lt $ipItems.Count; $i++) {
    $it = $ipItems[$i]
    if ([int]$it["Type"].GetValue[int]() -eq 4) {
        [void]$possessedSongIds.Add([int]$it["Id"].GetValue[int]())
    }
}

# Clean up any leftover <font=...> tags in previously converted tja* entries & index existing titles
$existingTitles = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::Ordinal)
if ($useExistingOut) {
    $langProps = @("japaneseText", "englishUsText", "frenchText", "italianText", "germanText", "spanishText", "chineseTText", "chineseSText", "koreanText")
    for ($i = 0; $i -lt $wdItems.Count; $i++) {
        $kVal = [string]$wdItems[$i]["key"].GetValue[string]()
        if ($kVal -match '^song_(?:sub_)?tja') {
            foreach ($propName in $langProps) {
                $rawVal = [string]$wdItems[$i][$propName].GetValue[string]()
                $cleanedVal = Strip-RichTextTags $rawVal
                if ($rawVal -ne $cleanedVal) {
                    $wdItems[$i][$propName] = $cleanedVal
                }
            }
        }
    }
}
for ($i = 0; $i -lt $miItems.Count; $i++) {
    $sid = [string]$miItems[$i]["id"].GetValue[string]()
    $wKey = "song_$sid"
    if ($wdKeyToIdx.ContainsKey($wKey)) {
        $wObj = $wdItems[$wdKeyToIdx[$wKey]]
        $nJa = Normalize-SongTitle ([string]$wObj["japaneseText"].GetValue[string]())
        $nEn = Normalize-SongTitle ([string]$wObj["englishUsText"].GetValue[string]())
        if (-not [string]::IsNullOrEmpty($nJa)) { [void]$existingTitles.Add($nJa) }
        if (-not [string]::IsNullOrEmpty($nEn)) { [void]$existingTitles.Add($nEn) }
    }
}

# 3. Scan existing cache slots in OutputDir\Cache Data
$slotBytesMap = @{}
$existingCacheFiles = @{}
if ($Reset) {
    # When resetting from base, clear previous SDCache slots >= StartCacheSlot and generated presong previews
    Get-ChildItem -LiteralPath $outCacheRoot -Directory -Filter "SDCache.*" -ErrorAction SilentlyContinue | ForEach-Object {
        if ($_.Name -match '^SDCache\.(\d+)$') {
            $sNum = [int]$Matches[1]
            if ($sNum -ge $StartCacheSlot) {
                Remove-Item -LiteralPath $_.FullName -Recurse -Force
            }
        }
    }
    Get-ChildItem -LiteralPath $outPresongDir -Filter "PSONG_TJA*.acb" -File -ErrorAction SilentlyContinue | Remove-Item -Force
}
Get-ChildItem -LiteralPath $outCacheRoot -Directory -Filter "SDCache.*" -ErrorAction SilentlyContinue | ForEach-Object {
    if ($_.Name -match '^SDCache\.(\d+)$') {
        $sNum = [int]$Matches[1]
        [long]$sum = 0
        Get-ChildItem -LiteralPath $_.FullName -File | ForEach-Object {
            $sum += $_.Length
            $existingCacheFiles[$_.Name] = $_.FullName
        }
        $slotBytesMap[$sNum] = $sum
    }
}

$maxSlotBytes = [long]$MaxSlotMB * 1024L * 1024L
$currentSlot = $StartCacheSlot
if (-not $slotBytesMap.ContainsKey($currentSlot)) { $slotBytesMap[$currentSlot] = 0L }
while ($slotBytesMap[$currentSlot] -ge $maxSlotBytes) {
    $currentSlot++
    if ($currentSlot -gt 98) { throw "All SDCache slots up to 0098 are full." }
    if (-not $slotBytesMap.ContainsKey($currentSlot)) { $slotBytesMap[$currentSlot] = 0L }
}

# 4. Discover .tja files
if (-not [string]::IsNullOrWhiteSpace($TjaListFile) -and (Test-Path -LiteralPath $TjaListFile)) {
    $tjaFiles = @(
        Get-Content -LiteralPath $TjaListFile -Encoding UTF8 |
            ForEach-Object { $_.Trim() } |
            Where-Object { -not [string]::IsNullOrWhiteSpace($_) -and (Test-Path -LiteralPath $_) } |
            ForEach-Object { Get-Item -LiteralPath $_ }
    )
} else {
    $tjaFiles = @(Get-ChildItem -Path $SourceDir -Filter "*.tja" -Recurse | Where-Object {
        $_.FullName -notmatch '[\\/]\.cache[\\/]' -and $_.FullName -notmatch '[\\/]ESE_clone[\\/]'
    })
}
if (-not [string]::IsNullOrWhiteSpace($Filter)) {
    $tjaFiles = @($tjaFiles | Where-Object { $_.FullName -like "*$Filter*" })
}
if ($Limit -gt 0) {
    $tjaFiles = @($tjaFiles | Select-Object -First $Limit)
}

$totalCount = $tjaFiles.Count
Write-Host "Found $totalCount TJA file(s) to convert (Parallelism: x$MaxParallel)." -ForegroundColor Green
$nextUid = $StartUniqueId
$convertedCount = 0
$skippedExistingCount = 0
$duplicateCount = 0
$excludedCount = 0
$skipOrExclDone = 0

# Phase 1: Parallel pre-scan, then sequential deduplicate & deterministic UniqueId assignment
$workItems = [System.Collections.Generic.List[TaikoSwitch.SongWorkItem]]::new()
$tmpWorkRoot = Join-Path $outCacheRoot ("_work_" + $PID)
$tjaPathList = [string[]]@($tjaFiles | ForEach-Object { $_.FullName })
$preScanned = [TaikoSwitch.TjaQuickMetaReader]::PreScanParallel($tjaPathList, $SourceDir, [bool]$IncludeNonStandard, $fromFileMethod, $MaxParallel)

foreach ($pre in $preScanned) {
    $tjaPath = $pre.TjaPath
    $songDir = $pre.SongDir
    $baseName = $pre.BaseName
    try {
        if ($pre.Excluded) {
            Write-Host "[Exclude] '$baseName' (special mode / dojo / tower)" -ForegroundColor DarkGray
            $excludedCount++
            $skipOrExclDone++
            Write-Host "PROGRESS:$skipOrExclDone/$totalCount"
            continue
        }
        if (-not $pre.Success) {
            Write-Warning "Failed during pre-check '$tjaPath': $($pre.ErrorMessage)"
            $skipOrExclDone++
            Write-Host "PROGRESS:$skipOrExclDone/$totalCount"
            continue
        }

        $hashHex = "{0:x8}" -f ([uint32]$pre.FileHash)
        $songId = "tja$hashHex"
        $songUpper = $songId.ToUpperInvariant()
        $songFileName = "SONG_$songUpper"
        $previewFileName = "PSONG_$songUpper"

        if ((-not $Force) -and (-not $Reset) -and $miIdToIdx.ContainsKey($songId)) {
            $existUid = [int]$miItems[$miIdToIdx[$songId]]["uniqueId"].GetValue[int]()
            $existBundleName = "{0:0000}_swtaiko_001" -f $existUid
            $previewOk = $SkipPreviewAudio -or (Test-Path (Join-Path $outPresongDir "$previewFileName.acb"))
            if ($existingCacheFiles.ContainsKey($existBundleName) -and $previewOk) {
                Write-Host "[Skip] '$baseName' ($songId / uid=$existUid) is already converted." -ForegroundColor DarkGray
                $skippedExistingCount++
                $skipOrExclDone++
                Write-Host "PROGRESS:$skipOrExclDone/$totalCount"
                continue
            }
        }

        $tDefault = $pre.TDefault
        $tEn = $pre.TEn
        $normJa = Normalize-SongTitle $tDefault
        $normEn = Normalize-SongTitle $tEn
        if (-not $AllowDuplicates) {
            if (((-not [string]::IsNullOrEmpty($normJa)) -and $existingTitles.Contains($normJa)) -or
                ((-not [string]::IsNullOrEmpty($normEn)) -and $existingTitles.Contains($normEn))) {
                Write-Host "[Skip Duplicate] '$baseName' (title='$tDefault')" -ForegroundColor DarkGray
                $duplicateCount++
                $skipOrExclDone++
                Write-Host "PROGRESS:$skipOrExclDone/$totalCount"
                continue
            }
        }

        $wavePath = Join-Path $songDir $pre.Wave
        if (-not (Test-Path $wavePath)) {
            $altWave = Get-ChildItem -Path $songDir -Include "*.ogg", "*.wav", "*.mp3" -File | Select-Object -First 1
            if ($null -eq $altWave) {
                Write-Warning "Skipping '$([System.IO.Path]::GetFileName($tjaPath))' (audio file '$($pre.Wave)' not found)"
                $skipOrExclDone++
                Write-Host "PROGRESS:$skipOrExclDone/$totalCount"
                continue
            }
            $wavePath = $altWave.FullName
        }

        if (-not [string]::IsNullOrEmpty($normJa)) { [void]$existingTitles.Add($normJa) }
        if (-not [string]::IsNullOrEmpty($normEn)) { [void]$existingTitles.Add($normEn) }

        # Assign UniqueId
        if ($miIdToIdx.ContainsKey($songId)) {
            $uid = [int]$miItems[$miIdToIdx[$songId]]["uniqueId"].GetValue[int]()
        } else {
            $foundUid = $false
            for ($c = [Math]::Max(0, $nextUid); $c -le $MaxUniqueId; $c++) {
                if (-not $usedUniqueIds.Contains($c)) { $nextUid = $c; $foundUid = $true; break }
            }
            if (-not $foundUid) {
                for ($c = 0; $c -lt $StartUniqueId; $c++) {
                    if (-not $usedUniqueIds.Contains($c)) { $nextUid = $c; $foundUid = $true; break }
                }
            }
            if (-not $foundUid) {
                throw "No free UniqueId slots remaining (max=$MaxUniqueId). Increase -MaxUniqueId."
            }
            $uid = $nextUid
            [void]$usedUniqueIds.Add($uid)
        }

        $bundleFileName = "{0:0000}_swtaiko_001" -f $uid

        $wi = [TaikoSwitch.SongWorkItem]::new()
        $wi.TjaPath = $tjaPath
        $wi.SongDir = $songDir
        $wi.BaseName = $baseName
        $wi.WavePath = $wavePath
        $wi.SongId = $songId
        $wi.SongUpper = $songUpper
        $wi.SongFileName = $songFileName
        $wi.PreviewFileName = $previewFileName
        $wi.UniqueId = $uid
        $wi.BundleFileName = $bundleFileName
        $wi.SongDelay = $pre.SongDelay
        $wi.DemoStart = $pre.DemoStart
        $wi.SkipPreviewAudio = [bool]$SkipPreviewAudio
        $wi.IncludeNonStandard = [bool]$IncludeNonStandard
        $wi.Skip2PFumen = [bool]$Skip2PFumen
        $wi.SkipPracticeCsv = [bool]$SkipPracticeCsv
        $wi.TmpBundlePath = Join-Path $outCacheRoot ("_tmp_" + $bundleFileName)
        $wi.OutPresongDir = $outPresongDir
        $wi.TmpWorkRoot = $tmpWorkRoot
        $wi.SourceDir = $SourceDir
        $wi.TDefault = $tDefault
        $wi.TEn = $tEn
        $wi.TTw = $pre.TTw
        $wi.TCn = $pre.TCn
        $wi.TKo = $pre.TKo
        $wi.SDefault = $pre.SDefault
        $wi.SEn = $pre.SEn
        $wi.STw = $pre.STw
        $wi.SCn = $pre.SCn
        $wi.SKo = $pre.SKo
        $wi.Stars = $pre.Stars
        $wi.Shinuchi = $pre.Shinuchi
        $wi.Branches = $pre.Branches
        $workItems.Add($wi)
    } catch {
        Write-Warning "Failed during pre-check '$tjaPath': $_"
        $skipOrExclDone++
        Write-Host "PROGRESS:$skipOrExclDone/$totalCount"
    }
}

# Phase 2: Parallel chart/audio/UnityFS conversion across CPU cores
$results = $null
try {
    New-Item -ItemType Directory -Force -Path $tmpWorkRoot | Out-Null
    $results = [TaikoSwitch.ParallelSongConverter]::ConvertAll($workItems, $convCtx, $typeBlob49, $typeBlob142, $MaxParallel, $skipOrExclDone, $totalCount)
} finally {
    if (Test-Path $tmpWorkRoot) {
        Remove-Item -LiteralPath $tmpWorkRoot -Recurse -Force -ErrorAction SilentlyContinue
    }
}

# Phase 3: Assign SDCache slots (auto split) & update metadata tables in UniqueId order
foreach ($res in $results) {
    if ($res.Excluded) {
        $excludedCount++
        continue
    }
    if (-not $res.Success) { continue }

    $item = $res.Item
    $uid = $item.UniqueId
    $songId = $item.SongId
    $bundleFileName = $item.BundleFileName
    $tmpBundlePath = $item.TmpBundlePath
    $bundleSize = $res.BundleSize

    if ($existingCacheFiles.ContainsKey($bundleFileName)) {
        $targetPath = $existingCacheFiles[$bundleFileName]
        $oldSize = (Get-Item -LiteralPath $targetPath).Length
        if ($targetPath -match 'SDCache\.(\d+)[\\/]') {
            $oldSlot = [int]$Matches[1]
            $slotBytesMap[$oldSlot] = [Math]::Max(0L, $slotBytesMap[$oldSlot] - $oldSize)
        }
        Remove-Item -LiteralPath $targetPath -Force
        $existingCacheFiles.Remove($bundleFileName)
    }

    while (($slotBytesMap[$currentSlot] -gt 0) -and (($slotBytesMap[$currentSlot] + $bundleSize) -gt $maxSlotBytes)) {
        $currentSlot++
        if ($currentSlot -gt 98) {
            Remove-Item -LiteralPath $tmpBundlePath -Force
            throw "Exceeded maximum SDCache slot 0098."
        }
        if (-not $slotBytesMap.ContainsKey($currentSlot)) { $slotBytesMap[$currentSlot] = 0L }
    }

    $slotDir = Join-Path $outCacheRoot ("SDCache.{0:0000}" -f $currentSlot)
    New-Item -ItemType Directory -Force -Path $slotDir | Out-Null
    $finalCachePath = Join-Path $slotDir $bundleFileName
    Move-Item -LiteralPath $tmpBundlePath -Destination $finalCachePath -Force
    $slotBytesMap[$currentSlot] += $bundleSize
    $existingCacheFiles[$bundleFileName] = $finalCachePath

    $stars = $item.Stars
    $shinuchi = $item.Shinuchi
    $branches = $item.Branches

    $starE = if ($stars[0] -gt 0) { $stars[0] } else { $stars[3] }
    $starN = if ($stars[1] -gt 0) { $stars[1] } else { $stars[3] }
    $starH = if ($stars[2] -gt 0) { $stars[2] } else { $stars[3] }
    $starM = if ($stars[3] -gt 0) { $stars[3] } else { 5 }
    $starX = $stars[4]

    $shinE = if ($shinuchi[0] -gt 0) { $shinuchi[0] } else { $shinuchi[3] }
    $shinN = if ($shinuchi[1] -gt 0) { $shinuchi[1] } else { $shinuchi[3] }
    $shinH = if ($shinuchi[2] -gt 0) { $shinuchi[2] } else { $shinuchi[3] }
    $shinM = if ($shinuchi[3] -gt 0) { $shinuchi[3] } else { 1000 }
    $shinX = if ($shinuchi[4] -gt 0) { $shinuchi[4] } else { 1000 }

    $miEntry = [System.Text.Json.Nodes.JsonObject]::new()
    $miEntry["uniqueId"] = $uid
    $miEntry["id"] = $songId
    $miEntry["songFileName"] = $item.SongFileName
    $miEntry["order"] = 900000 + $uid
    $miEntry["genreNo"] = $res.GenreNo
    $miEntry["debug"] = $false
    $miEntry["branchEasy"] = [bool]$branches[0]
    $miEntry["branchNormal"] = [bool]$branches[1]
    $miEntry["branchHard"] = [bool]$branches[2]
    $miEntry["branchMania"] = [bool]$branches[3]
    $miEntry["branchUra"] = [bool]$branches[4]
    $miEntry["starEasy"] = $starE
    $miEntry["starNormal"] = $starN
    $miEntry["starHard"] = $starH
    $miEntry["starMania"] = $starM
    $miEntry["starUra"] = $starX
    $miEntry["shinutiEasy"] = $shinE
    $miEntry["shinutiNormal"] = $shinN
    $miEntry["shinutiHard"] = $shinH
    $miEntry["shinutiMania"] = $shinM
    $miEntry["shinutiUra"] = $shinX
    $miEntry["shinutiEasyDuet"] = $shinE
    $miEntry["shinutiNormalDuet"] = $shinN
    $miEntry["shinutiHardDuet"] = $shinH
    $miEntry["shinutiManiaDuet"] = $shinM
    $miEntry["shinutiUraDuet"] = $shinX
    Upsert-JsonItem $miItems $miIdToIdx $songId $miEntry

    $kwParts = @($item.TDefault, $item.TEn, $item.SDefault, $item.BaseName) | Where-Object { -not [string]::IsNullOrWhiteSpace($_) } | Select-Object -Unique

    $sdEntry = [System.Text.Json.Nodes.JsonObject]::new()
    $sdEntry["uniqueId"] = $uid
    $sdEntry["id"] = $songId
    $sdEntry["isLock"] = $false
    $sdEntry["exclusionSongSelect"] = $false
    $sdEntry["session"] = $false
    $sdEntry["isOnlineUsed"] = $false
    $sdEntry["DLC"] = $DlcKey
    $sdEntry["isRecording"] = $true
    $sdEntry["isNew"] = $false
    $sdEntry["HasInPackage"] = "2"
    $sdEntry["HasPreviewInPackage"] = (-not [bool]$item.SkipPreviewAudio)
    $sdEntry["Reserve1"] = ""
    $sdEntry["Reserve2"] = ""
    $sdEntry["Reserve3"] = ""
    $sdEntry["previewPos"] = 0
    $sdEntry["fumenOffsetPos"] = 0
    $sdEntry["playable_region_list"] = "1,2,3"
    $sdEntry["subscription_region_list"] = "1,2,3"
    $sdEntry["dlc_region_list"] = "1,2,3"
    $sdEntry["calorie_e"] = 0
    $sdEntry["calorie_n"] = 0
    $sdEntry["calorie_e_1furi"] = 0.0277083333333333
    $sdEntry["calorie_n_1furi"] = 0.0277083333333333
    $sdEntry["dancerSet"] = ""
    $sdEntry["KeyWord"] = ($kwParts -join ",")
    Upsert-JsonItem $sdItems $sdIdToIdx $songId $sdEntry

    $wordSpecs = @(
        @{ Key = "song_$songId"; JA = $item.TDefault; EN = $item.TEn; TW = $item.TTw; CN = $item.TCn; KO = $item.TKo },
        @{ Key = "song_sub_$songId"; JA = $item.SDefault; EN = $item.SEn; TW = $item.STw; CN = $item.SCn; KO = $item.SKo },
        @{ Key = "song_detail_$songId"; JA = ""; EN = $item.TDefault; TW = $item.TDefault; CN = $item.TDefault; KO = $item.TDefault }
    )
    foreach ($ws in $wordSpecs) {
        $wdObj = [System.Text.Json.Nodes.JsonObject]::new()
        $wdObj["key"] = $ws.Key
        $wdObj["japaneseText"] = $ws.JA
        $wdObj["englishUsText"] = $ws.EN
        $wdObj["englishUsFontType"] = Resolve-FontType $ws.EN 3
        $wdObj["frenchText"] = $ws.EN
        $wdObj["frenchFontType"] = Resolve-FontType $ws.EN 3
        $wdObj["italianText"] = $ws.EN
        $wdObj["italianFontType"] = Resolve-FontType $ws.EN 3
        $wdObj["germanText"] = $ws.EN
        $wdObj["germanFontType"] = Resolve-FontType $ws.EN 3
        $wdObj["spanishText"] = $ws.EN
        $wdObj["spanishFontType"] = Resolve-FontType $ws.EN 3
        $wdObj["chineseTText"] = $ws.TW
        $wdObj["chineseTFontType"] = Resolve-FontType $ws.TW 1
        $wdObj["chineseSText"] = $ws.CN
        $wdObj["chineseSFontType"] = Resolve-FontType $ws.CN 4
        $wdObj["koreanText"] = $ws.KO
        $wdObj["koreanFontType"] = Resolve-FontType $ws.KO 2
        Upsert-JsonItem $wdItems $wdKeyToIdx $ws.Key $wdObj
    }

    if (-not $possessedSongIds.Contains($uid)) {
        [void]$possessedSongIds.Add($uid)
        $ipObj = [System.Text.Json.Nodes.JsonObject]::new()
        $ipObj["Type"] = 4
        $ipObj["Id"] = $uid
        $ipObj["Value"] = 1
        $ipItems.Add($ipObj)
    }

    $convertedCount++
}

# 5. Save updated metadata UnityFS bundles in parallel
Write-Host "Packing ReadAssets UnityFS bundles in parallel ($($miItems.Count) total songs)..." -ForegroundColor Cyan
Write-MetadataBundles $outReadAssetsDir

$swTotal.Stop()
$elapsedSec = [Math]::Round($swTotal.Elapsed.TotalSeconds, 2)
Write-Host "Done in ${elapsedSec}s (x$MaxParallel)! Newly converted: $convertedCount, Skipped(existing): $skippedExistingCount, Skipped(duplicate): $duplicateCount, Excluded(genre/dojo): $excludedCount" -ForegroundColor Green
Write-Host "  RomFS  : $OutputDir\atmosphere\contents\$TitleId" -ForegroundColor Green
Write-Host "  Caches :" -ForegroundColor Green
foreach ($sNum in ($slotBytesMap.Keys | Sort-Object)) {
    $sDir = Join-Path $outCacheRoot ("SDCache.{0:0000}" -f $sNum)
    if (Test-Path $sDir) {
        $cnt = (Get-ChildItem -LiteralPath $sDir -File).Count
        $mb = [Math]::Round($slotBytesMap[$sNum] / 1MB, 2)
        Write-Host ("    SDCache.{0:0000} : {1} file(s), {2} MB" -f $sNum, $cnt, $mb)
    }
}

if (-not [string]::IsNullOrWhiteSpace($SyncToSD)) {
    if ($SyncToSD -match '^[A-Za-z]:$') { $SyncToSD += '\' }
    $srcAtmo = Join-Path $OutputDir "atmosphere\contents\$TitleId"
    $sdAtmo = Join-Path $SyncToSD "atmosphere\contents\$TitleId"
    Write-Host "Syncing atmosphere RomFS to Switch SD ($sdAtmo) via robocopy /MT:16..." -ForegroundColor Cyan
    & robocopy $srcAtmo $sdAtmo /E /XO /MT:16 /NFL /NDL /NJH
    Write-Host "SD Sync completed! (Note: Import Cache Data\SDCache.XXXX via JKSV or DBI MTP Responder.)" -ForegroundColor Green
}
