# Rust port design for tja-to-switch-converter

Date: 2026-12-12

## Intent

Replace the PowerShell GUI and CLI with a Rust program. The Rust program must
be faster to start and lighter to run, but must produce the same Switch output
as the current tool. Keep the old PowerShell files in the repo during the
migration so the working tool is never lost.

The user picked these constraints in discussion:

- Port all code that can be written in Rust. Do not keep PowerShell as the
  host language.
- Keep the game DLLs for the parts that Rust cannot replace: chart conversion
  (`tja2fumen.dll`), audio conversion (`RF.TekaTeka.dll`), and CRI ACB table
  editing (`SonicAudioLib.dll`). Call them through a thin .NET bridge, not
  through PowerShell.
- Build the CLI first. Add the egui/eframe GUI only after the CLI matches the
  old tool.
- Work in the `rust-port` git worktree, then push to the existing origin:
  `https://github.com/shimi0403/tja-to-switch-converter.git`.

## Goals

- Rust CLI with the same flags and output layout as `tja_to_switch.ps1`.
- Pure-Rust UnityFS v7 and SerializedFile v22 reader/writer with LZ4 block
  codec, byte-compatible with `UnityFsHelper.cs`.
- Pure-Rust metadata work: JSON tables, dedupe, genre rules, UniqueId and
  SDCache slot allocation, Steam `.bin` decrypt, TJA title scan, MurmurHash2.
- A .NET 8 console bridge that wraps only the game DLL calls. Rust starts it
  once per conversion run as `dotnet Bridge.dll`. The bridge speaks
  line-delimited JSON over stdin/stdout. .NET 8 runtime is required at run
  time; .NET 8 SDK is installed for development.
- Song IDs come from `TjaSongInfo.FileHash` returned by the bridge `pre_scan`
  call. Pure-Rust MurmurHash2 is used only if a cross-check proves it matches
  that hash byte for byte.
- egui/eframe GUI with the same controls as the current WinForms GUI, Japanese
  and English screens, always-English log, and title reload on language change.
- Automated tests for the binary formats and the pure-Rust logic.

## Non-goals

- Do not reimplement HCA encoding, CRI ACB writing, or fumen/CSV conversion.
  Those stay in the game DLLs.
- Do not include game data, charts, audio, or DLLs in the repo. The user
  supplies the game install and DLLs as today.
- Do not change the output directory, naming, or slot rules.
- Do not add macOS or Linux support. The game DLLs are Windows assemblies.
- Do not keep the WinForms GUI after the egui GUI reaches parity.

## Constraints

- Windows only. The game lives under a Steam library next to `BepInEx`.
- The bridge needs a .NET runtime and the same bulk DLL load order as the
  PowerShell script (`BepInEx\core`, `BepInEx\interop`, plugin dir) before it
  calls any game assembly.
- Shift-JIS is needed for old TJA files. Use `encoding_rs` or an equivalent
  Rust crate.
- JSON key order and escaping matter. Use `serde_json` with the `preserve_order`
  feature and write UTF-8 without BOM.
- The tests must not use copyrighted game assets. Build tiny synthetic
  bundles, TJA files, and WAV files as fixtures.

## Architecture

Cargo workspace at the repo root:

- `crates/unityfs` — pure Rust. LZ4 block compress/decompress, UnityFS v7
  reader/writer, SerializedFile v22 type tree and object table, TextAsset and
  AssetBundle objects. No dependency on the bridge.
- `crates/converter-core` — pure Rust. Reads base bundles, edits the four
  metadata tables, decrypts Steam `.bin`, scans TJA headers, computes song IDs
  and hashes, applies exclusion and dedupe rules, allocates UniqueIds and
  cache slots, writes bundles through `unityfs`.
- `crates/bridge` — small C# project built with `dotnet build`. Exposes the
  game DLL calls as JSON-line requests: `pre_scan`, `convert_song`,
  `convert_audio`, `patch_acb_cue`, `compute_hash`. It loads all BepInEx DLLs
  in the same order as the current script.
- `crates/cli` — `clap` command line with the current 27 flags, progress lines
  in the `PROGRESS:cur/total` form, and the same summary output.
- `crates/gui` — eframe/egui, added in phase 5. Reads and writes the same
  settings, starts the CLI binary as a child process, and parses its progress
  lines.

Rust talks to the bridge as a child process, not by hosting the CLR in-process.
The game assemblies use reflection and their own load context; a separate
process keeps that isolation and avoids fragile CLR hosting code. Startup cost
is one extra process per conversion, which is small next to a 3000-song run.

The bridge is a .NET 8 console application, not a library-only DLL. Rust
launches it as `dotnet <path>/Bridge.dll`. The current tool already loads these
assemblies under PowerShell 7 on .NET 8, so the same runtime is expected to
work. If it does not, the fallback is a .NET Framework 4.8 bridge exe launched
directly; that changes only the bridge build, not the Rust side.

Parallelism stays in the bridge. Rust sends a batch of up to `MaxParallel`
requests with correlation IDs, the bridge processes the batch with
`Parallel.ForEach`, then writes the responses back in request order. This keeps
one bridge process and avoids a 3000-song sequential run. If a later phase
needs lower latency, replace the JSON transport with memory mapped files
without changing the bridge API.

## Phases

1. `unityfs` crate. Port `Lz4Decompress`, `Lz4Compress`, `ReadBundle`,
   `WriteBundle`, `ParseSerializedFile`, and `BuildSerializedFile`. Unit tests
   round-trip synthetic bundles. Cross-check byte output against
   `UnityFsHelper.cs` on the same fixture.
2. `bridge` C# project. Wrap only the five calls above. Contract tests feed it
   a synthetic TJA and a silent WAV and assert the returned shapes.
3. `converter-core`. Port metadata JSON edits, Steam decrypt, genre rules,
   dedupe, slot allocation, and TJA quick scan. Unit tests for each pure rule.
4. `cli`. Port the full pipeline and flags. Run an end-to-end comparison: same
   inputs through PowerShell CLI and Rust CLI, then compare the output tree
   file names and bundle bytes. This is the parity gate. It is a local opt-in
   Rust integration test gated by `TJA_BASE_DIR`, `GAME_ROOT`, and
   `BRIDGE_DLL` environment variables, ignored by default. CI runs only the
   synthetic tests. The test writes a small manifest of file names and SHA-256
   hashes for each tree and diffs the manifests; it does not need game data in
   the repo.
5. `gui`. Port the WinForm controls to egui with the existing language split,
   always-English log, and title reload. Keep the CLI as the conversion engine.
   The current WinForms GUI has no saved settings, only a temp selection file
   and a command line language flag. The Rust GUI keeps that behavior in phase
   5 and may add a settings file in a later phase.
6. Delete the PowerShell scripts and launchers after parity and update the
   README. Push the worktree branch to origin and open a pull request.

`docs/superpowers/specs/2026-12-12-rust-port-design.md` is the source of truth
for phase boundaries. A phase is done only when its tests pass and the previous
phase's output is unchanged.

## Risks

- Exact byte compatibility is the main risk. The bundle writer must match
  padding, block flags, alignment, and type blob order. Phase 1 compares
  output with the C# writer before any other phase builds on it.
- Game DLL behavior can change with game updates. The bridge isolates that
  dependency and reports the DLL version in its startup line.
- `serde_json` with `preserve_order` costs more memory than the default map.
  The metadata files are small, so this is acceptable.
- .NET must be present at runtime. The README must state the version. The
  bridge is built once during development and shipped as a compiled DLL.

## Builder choices left open

- Exact crate versions and Rust feature flags.
- The JSON schema of each bridge request and response, as long as it carries
  the same fields the game DLL calls need.
- How to expose the bridge DLL path to the CLI (argument or config file).
- Whether the GUI embeds the CLI as a library or starts it as a process.
  Starting it as a process is the default because it matches the current tool.
