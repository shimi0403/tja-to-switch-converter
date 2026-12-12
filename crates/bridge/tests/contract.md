# Bridge contract checklist

Executed by: `dotnet run --project crates/bridge -- --self-test`
(exit code 0 only when every assertion passes). The self-test spawns the
bridge as a child process (`dotnet Bridge.dll`), feeds JSON lines on stdin,
and checks the JSON lines on stdout plus the process exit code. It needs
**no game DLLs** and must pass on a machine without the game installed.

## Pinned values

- `file_hash` is a raw `uint32` JSON number (never a formatted string).
  Rust formats song IDs as `tja{file_hash:x8}` (lower-case, zero-padded to
  8 digits). Pinned example: `file_hash` 305441741 formats to exactly
  `tja1234abcd` (`0x1234abcd` == 305441741). Note: the brief's interface
  example number 305419896 is `0x12345678` (formats to `tja12345678`);
  the pinned string `tja1234abcd` is kept verbatim with its matching
  number. The self-test asserts this formatting rule directly so Task 3
  can assert the same string.
- Every response carries the request `id`. Errors are
  `{"id":n,"ok":false,"error":"..."}`.
- `{"id":n,"op":"end"}` emits no response line and exits with code 0.
  EOF on stdin (without `end`) also exits 0.

## Assertions

1. **pre_scan returns file_hash for a synthetic TJA** — the self-test
   generates a minimal TJA in a temp directory and sends one `pre_scan`
   request for it.
   - With game DLLs bound (real `GAME_ROOT` reachable): response is
     `{"id":1,"ok":true,"items":[{"path":"...","file_hash":<uint32>,
     "title_ja":"...","title_en":"...", ...}]}` with one item in request
     order, and `tja{file_hash:x8}` matches `^tja[0-9a-f]{8}$`.
   - Without game DLLs (the expected case on a clean machine): response is
     `ok:false` and the error names the missing assembly
     (`RF.TekaTeka.dll`). The self-test prints which branch ran.
2. **Unknown op returns ok:false** — `{"id":2,"op":"bogus"}` returns
   `{"id":2,"ok":false,"error":"...unknown op..."}` and the process keeps
   running (proved by the later assertions).
3. **Empty plugin directory returns an error naming the missing DLL** —
   with `GAME_ROOT` pointed at an empty temp directory, a DLL-needing op
   (`pre_scan`, and also `compute_hash` / `convert_audio` /
   `patch_acb_cue` / `convert_song`) returns `ok:false` with an error
   naming the missing assembly path (contains `RF.TekaTeka.dll`). The
   bridge never crashes and never throws unhandled.
4. **end exits with code 0** — after `{"id":99,"op":"end"}` the child
   process exits promptly with exit code 0.

Extra defensive assertion (beyond the four above): a malformed JSON line
returns `ok:false` (with `id:0` when no id can be read) and does not kill
the loop.

## DLL binding notes (verified by reading, exercised only with real DLLs)

Bulk load order mirrors `tja_to_switch.ps1:104-122`: `BepInEx/core`, then
`BepInEx/interop`, then `BepInEx/plugins/RF.TekaTeka`, then explicit
`LoadFrom` of `tja2fumen.dll`, `RF.TekaTeka.dll`, `SonicAudioLib.dll`
with the Costura attach shim. Binding is lazy: protocol handling,
unknown-op errors, and `end` work before any game assembly is touched.
