# Bridge contract checklist

Executed by: `dotnet run --project crates/bridge -- --self-test`
(or `Bridge.exe --self-test`). Exit code 0 only when every assertion
passes. The self-test spawns the bridge as a child process, feeds JSON
lines on stdin, and checks the JSON lines on stdout plus the process
exit code. It needs **no `tja2fumen.dll`** and must pass on a clean
machine.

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

1. **MurmurHash2 & pre_scan** — checks the 7 pinned MurmurHash2 vectors in
   process, then sends `pre_scan` for a synthetic `.tja` file.
   - With `tja2fumen.dll` reachable: response is
     `{"id":1,"ok":true,"items":[{"path":"...","file_hash":<uint32>,
     "title_ja":"...","title_en":"...", ...}]}` with one item in request
     order, and `tja{file_hash:x8}` matches `^tja[0-9a-f]{8}$`.
   - Without `tja2fumen.dll` (the expected case on a clean machine): response is
     `ok:false` and the error names the missing assembly
     (`tja2fumen.dll`). The self-test prints which branch ran.
2. **Unknown op returns ok:false** — `{"id":2,"op":"bogus"}` returns
   `{"id":2,"ok":false,"error":"...unknown op..."}` and the process keeps
   running (proved by the later assertions).
3. **Missing `tja2fumen.dll` handling** — with `GAME_ROOT` pointed at an
   empty temp directory: `compute_hash` succeeds without external DLLs
   (`ok:true` + numeric `hash`), while `convert_audio` / `patch_acb_cue` /
   `convert_song` return `ok:false` naming `tja2fumen.dll`. The bridge
   never crashes and never throws unhandled.
4. **end exits with code 0** — after `{"id":99,"op":"end"}` the child
   process exits promptly with exit code 0.

Extra defensive assertion (beyond the four above): a malformed JSON line
returns `ok:false` (with `id:0` when no id can be read) and does not kill
the loop.

## DLL binding notes

Only `tja2fumen.dll` is loaded (resolving `TJA2FUMEN_DLL`, `--game-root` /
`GAME_ROOT`, `Bridge.exe` directory, or upward discovery) and
`Costura.AssemblyLoader.Attach()` provides `SonicAudioLib`, `NAudio`,
`NVorbis`, `VGAudio`, and `Ude`. Binding is lazy: protocol handling,
`compute_hash`, unknown-op errors, and `end` work before `tja2fumen.dll`
is touched.
