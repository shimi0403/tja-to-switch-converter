# Bridge (.NET 8 game-DLL wrapper)

Thin C# console app that wraps the game DLL calls so Rust never needs
PowerShell. Rust launches it once per conversion run:

```
dotnet <path>/Bridge.dll [--game-root <GAME_ROOT>]
```

Published self-contained (single-file) for shipping, so no .NET
runtime installation is required at run time. Windows only (the
game plugins it wraps are Windows BepInEx assemblies).
No game data, charts, audio, or DLLs live in this repo; the bridge
loads them from the user's game install at run time.

## Protocol

Newline-delimited JSON on stdin/stdout: one request object per line,
one response object per line, UTF-8. Every response carries the
request `id`. Failures are `{"id":n,"ok":false,"error":"..."}` and
never kill the loop. `{"id":n,"op":"end"}` emits no response and exits
with code 0; EOF on stdin also exits 0. Blank lines are ignored.
A malformed line returns `ok:false` with `id:0` (or the parsed `id`
when one is present).

Batch ops (`pre_scan` paths, `convert_song` items, `compute_hash`
paths) are processed with `Parallel.ForEach`; items are returned in
request order. Optional `max_parallel` per request; default mirrors
`tja_to_switch.ps1`: clamp(`Environment.ProcessorCount`, 1, 12).

### Game root resolution

First non-empty wins: `--game-root` CLI arg, `GAME_ROOT` environment
variable, per-request `"game_root"` field (honoured only before the
first binding), then upward discovery (max 4 levels from the bridge
directory and the working directory) of a folder containing `BepInEx`
(same heuristic as `tja_to_switch_gui.ps1:65-70`).

DLL loading is **lazy**: protocol handling, unknown-op errors, and
`end` work before any game assembly is touched. The first op that
needs a game type bulk-loads `BepInEx/core`, then `BepInEx/interop`,
then `BepInEx/plugins/RF.TekaTeka` (same order as
`tja_to_switch.ps1:104-122`), then explicitly loads `tja2fumen.dll`,
`RF.TekaTeka.dll`, and `SonicAudioLib.dll` (with the Costura attach
shim). When the assemblies are absent, DLL-needing ops return
`ok:false` with an error naming every missing assembly path; the
bridge never crashes.

### Ops

**pre_scan** — `{"id":1,"op":"pre_scan","paths":["..."]}` →
`{"id":1,"ok":true,"items":[{"path":"...","file_hash":305441741,"title_ja":"...","title_en":"...", ...}]}`.
`file_hash` is the raw `uint32` number from `TjaSongInfo.FileHash`
(Rust formats song IDs as `tja{file_hash:x8}`; see the pinned format
below). Each item also carries `title_tw/cn/ko`, `subtitle_ja/en/tw/cn/ko`,
`wave`, `song_delay`, `demo_start`, `stars[5]`, `shinuchi_scores[5]`,
`branches[5]` — the same fields `TjaQuickMetaReader.PreScanParallel`
reads (`title_ja` is the default title: stripped `TitleJA`, falling
back to `Title`; other locales fall back to the default title).
A per-file failure yields `{"path":"...","error":"..."}` in place of
that item. The bridge always scans (no genre exclusion): exclusion
rules live in Rust (`converter-core`).

**compute_hash** (diagnostic only; song IDs come from `pre_scan`) —
single: `{"id":1,"op":"compute_hash","path":"..."}` →
`{"id":1,"ok":true,"hash":<uint32>}` using
`TekaTeka._3rdParty.MurmurHash2.Hash(byte[])`. Batch form:
`"paths":[...]` → `{"items":[{"path":"...","hash":<uint32>}|{"path":"...","error":"..."}]}`.

**patch_acb_cue** — `{"id":1,"op":"patch_acb_cue","acb_path":"...","cue_name":"...","output_path":"..."?}`
→ `{"id":1,"ok":true,"output_path":"...","size":<bytes>}` when
`output_path` is given (bytes are written there), otherwise
`{"id":1,"ok":true,"acb_base64":"...","size":<bytes>}`. Port of
`UpdateAcbCueName` (`UnityFsHelper.cs`), including the `CriLock`
around the CriTable load/save.

**convert_audio** — `{"id":1,"op":"convert_audio","wave_path":"...","cue_name":"...","is_preview":false,"offset_ms":0,"work_dir":"...","output_path":"..."?}`
→ same response shape as `patch_acb_cue`. Port of
`ConvertAudioToAcbBytes` (`.wav`/`.ogg`/`.mp3` by extension;
`is_preview`/`offset_ms` map to the HCA encode call). `work_dir`
defaults to a fresh temp directory; the per-call subdir is deleted
afterwards.

**convert_song** — `{"id":1,"op":"convert_song","work_dir":"..."?,"items":[{"tja_path":"...","wave_path":"...","song_id":"tja........","song_file_name":"SONG_...","preview_file_name":"PSONG_..."?,"song_delay":0,"demo_start":0.0,"skip_preview_audio":false,"skip_practice_csv":false}]}`
→ `{"id":1,"ok":true,"items":[...]}` with one result per item in
request order. Success item:
`{"song_id":"...","ok":true,"excluded":false,"fumen":{"e":"<base64>","n":"...","h":"...","m":"...","x":"..."},"csv_base64":"...","acb_base64":"...","preview_acb_base64":"..."}`.
`fumen` holds one copy per difficulty suffix (Easy→e, Normal→n,
Hard→h, Oni→m, Edit/Ura→x); 2P duplication is a bundle-layout step in
Rust, so it is not done here. `csv_base64` is present unless
`skip_practice_csv`; it includes the UTF-8 BOM prefix exactly as
`ConvertAll` writes practice CSVs. Audio follows `ConvertAll`: an
existing sibling `.acb` (or `P<wave>.acb` for preview) is cue-patched,
otherwise the wave is converted; preview bytes are returned (Rust
writes the `.acb` file). No-course / no-supported-difficulty items
return `{"song_id":"...","ok":false,"excluded":true,"error_message":"..."}`
(mirroring `SongWorkResult`); other failures return
`{"song_id":"...","ok":false,"excluded":false,"error_message":"Failed to convert '...': <message>"}`.
Genre exclusion is not applied (Rust decides inclusion).

## Pinned hash format

`file_hash` is a raw number; Rust formats `tja{file_hash:x8}`.
Pinned example for Task 3: `file_hash` **305441741** (`0x1234abcd`)
formats to exactly **`tja1234abcd`**. (The interface example number
305419896 in older notes is `0x12345678` → `tja12345678`; the pinned
string above is the one to assert.)

## Self-test

```
dotnet run --project crates/bridge -- --self-test
```

Exit code 0 means every assertion in `tests/contract.md` passed. The
self-test spawns `dotnet Bridge.dll` as a child process, drives the
real protocol with a generated synthetic TJA in a temp directory, and
needs **no game DLLs**: without a reachable game install it asserts
the missing-DLL error path and says so in its output. With real DLLs
reachable it asserts the real `pre_scan` hash path instead.

Build for shipping:

```
dotnet build crates/bridge -c Release
```
