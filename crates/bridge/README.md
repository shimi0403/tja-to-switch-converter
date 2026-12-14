# Bridge (.NET 8 tja2fumen wrapper)

Thin C# console app that wraps `tja2fumen.dll` so Rust never needs
PowerShell or `RF.TekaTeka.dll` / `SonicAudioLib.dll` / `BepInEx`.
Rust launches it once per conversion run:

```
Bridge.exe [--game-root <ROOT>]
```

Published self-contained (single-file) for shipping, so no .NET
runtime installation is required at run time. `tja2fumen.dll` already
bundles `SonicAudioLib`, `NAudio`, `NVorbis`, `VGAudio`, and `Ude` via
Costura, so `tja2fumen.dll` alone is sufficient.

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

### `tja2fumen.dll` resolution

First match wins:
1. `TJA2FUMEN_DLL` environment variable (exact file path)
2. Explicit root (`--game-root` CLI arg, `GAME_ROOT` env var, or
   per-request `"game_root"` field): checks `<root>/tja2fumen.dll`,
   then `<root>/BepInEx/plugins/RF.TekaTeka/tja2fumen.dll`
3. Auto-discovery: `tja2fumen.dll` next to `Bridge.exe`, then upward
   walk (max 4 levels from `AppContext.BaseDirectory` and working
   directory) checking `<dir>/tja2fumen.dll` and
   `<dir>/BepInEx/plugins/RF.TekaTeka/tja2fumen.dll`

DLL loading is **lazy**: protocol handling, `compute_hash`,
unknown-op errors, and `end` work before `tja2fumen.dll` is touched.
The first op that needs `tja2fumen.dll` loads it and invokes
`Costura.AssemblyLoader.Attach()`. When missing, ops return `ok:false`
naming `tja2fumen.dll`; the bridge never crashes.

### Ops

**pre_scan** — `{"id":1,"op":"pre_scan","paths":["..."]}` →
`{"id":1,"ok":true,"items":[{"path":"...","file_hash":305441741,"title_ja":"...","title_en":"...", ...}]}`.
`file_hash` is the raw `uint32` MurmurHash2 of the `.tja` file bytes
(Rust formats song IDs as `tja{file_hash:x8}`; see the pinned format
below). Metadata, stars, branches, `shinuchi_scores`, and `song_delay`
are parsed directly via `tja2fumen.Parsers.ParseTja` +
`Converters.ConvertTjaToFumen`.
A per-file failure yields `{"path":"...","error":"..."}` in place of
that item. The bridge always scans (no genre exclusion): exclusion
rules live in Rust (`converter-core`).

**compute_hash** (diagnostic only; built-in MurmurHash2 without DLLs) —
single: `{"id":1,"op":"compute_hash","path":"..."}` →
`{"id":1,"ok":true,"hash":<uint32>}`. Batch form:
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
