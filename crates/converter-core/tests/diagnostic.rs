//! Opt-in FileHash-vs-MurmurHash2 diagnostic (Task 3, Step 7,
//! re-scoped in fix round 1). This is NOT a PowerShell-vs-Rust parity
//! check: running the old tool end-to-end and comparing its output
//! tree/IDs against the Rust pipeline is the Task 6 parity script's
//! job, and no PowerShell is wired into this Rust test.
//!
//! Gated by `TJA_BASE_DIR` (tree of `.tja` files) and `BRIDGE_DLL`
//! (path to the built `Bridge.dll`, or a bridge executable). Skips
//! cleanly when either env var is unset; run with `-- --ignored`.
//!
//! Premise under test: `TjaSongInfo.FileHash` (bridge `pre_scan`)
//! equals MurmurHash2 over the raw file bytes (bridge `compute_hash`,
//! the old GUI's `ComputeSongIdsParallel` path). That premise is
//! UNVERIFIED — neither the bridge README (`compute_hash` is
//! "diagnostic only"; song IDs come from `pre_scan`) nor the sources
//! state that `FileHash` is defined as MurmurHash2 of the raw bytes.
//! A mismatch here therefore does not by itself prove either side
//! wrong; it only reports that the two hashes disagree on the given
//! files.
//!
//! What is compared: both hashes formatted as `tja{hash:08x}` —
//! `pre_scan` via `song_id`, `compute_hash` via the
//! PowerShell CLI's own formatting expression
//! (`"tja" + ("{0:x8}" -f [uint32]$hash)`, `tja_to_switch.ps1:608-609`)
//! replicated in this test. The formatting assertion is unchanged
//! from Step 7.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use converter_core::metadata::song_id;
use serde_json::{json, Value};

fn collect_tja(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(rd) => rd.filter_map(|e| e.ok().map(|e| e.path())).collect(),
        Err(_) => return,
    };
    entries.sort();
    for path in entries {
        if path.is_dir() {
            // Mirrors tja_to_switch.ps1:563-565 discovery exclusions.
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
            if matches!(name.as_deref(), Some(".cache") | Some("ESE_clone")) {
                continue;
            }
            collect_tja(&path, out);
        } else if path
            .extension()
            .map(|e| e.eq_ignore_ascii_case("tja"))
            .unwrap_or(false)
        {
            out.push(path);
        }
    }
}

fn spawn_bridge(bridge_dll: &str) -> Child {
    let mut cmd = if bridge_dll.to_lowercase().ends_with(".dll") {
        let mut c = Command::new("dotnet");
        c.arg(bridge_dll);
        c
    } else {
        Command::new(bridge_dll)
    };
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("failed to spawn bridge {bridge_dll}: {e}"))
}

fn run_bridge(bridge_dll: &str, req1: Value, req2: Value) -> (Value, Value) {
    let mut child = spawn_bridge(bridge_dll);
    let responses: HashMap<i64, Value> = {
        // Writer on its own thread: both requests carry every path, so
        // writing before reading deadlocks once the pipe buffers fill.
        let mut stdin = child.stdin.take().expect("bridge stdin");
        let writer = std::thread::spawn(move || {
            writeln!(stdin, "{req1}").unwrap();
            writeln!(stdin, "{req2}").unwrap();
            writeln!(stdin, "{{\"id\":3,\"op\":\"end\"}}").unwrap();
        });

        let stdout = child.stdout.take().expect("bridge stdout");
        let mut map = HashMap::new();
        for line in BufReader::new(stdout).lines() {
            let line = line.expect("read bridge response");
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let v: Value = serde_json::from_str(line).expect("bridge response is JSON");
            if let Some(id) = v.get("id").and_then(Value::as_i64) {
                map.insert(id, v);
            }
        }
        writer.join().expect("bridge writer thread");
        map
    };
    let status = child.wait().expect("wait bridge");
    assert!(status.success(), "bridge exited with {status}");
    let r1 = responses.get(&1).expect("pre_scan response").clone();
    let r2 = responses.get(&2).expect("compute_hash response").clone();
    (r1, r2)
}

#[test]
#[ignore = "requires TJA_BASE_DIR and BRIDGE_DLL env vars"]
fn file_hash_matches_murmur_diagnostic() {
    let (Ok(base), Ok(bridge)) = (std::env::var("TJA_BASE_DIR"), std::env::var("BRIDGE_DLL"))
    else {
        eprintln!("TJA_BASE_DIR or BRIDGE_DLL unset; skipping");
        return;
    };
    if base.is_empty() || bridge.is_empty() {
        eprintln!("TJA_BASE_DIR or BRIDGE_DLL empty; skipping");
        return;
    }

    let mut paths = Vec::new();
    collect_tja(Path::new(&base), &mut paths);
    assert!(!paths.is_empty(), "no .tja files under {base}");

    let path_strs: Vec<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let req1 = json!({"id": 1, "op": "pre_scan", "paths": path_strs});
    let req2 = json!({"id": 2, "op": "compute_hash", "paths": path_strs});
    let (scan, hashes) = run_bridge(&bridge, req1, req2);

    for (label, resp) in [("pre_scan", &scan), ("compute_hash", &hashes)] {
        assert_eq!(
            resp.get("ok"),
            Some(&Value::Bool(true)),
            "{label} failed: {}",
            resp.get("error").cloned().unwrap_or(Value::Null)
        );
    }

    let mut file_hash: HashMap<String, u64> = HashMap::new();
    let mut errors: Vec<String> = Vec::new();
    for item in scan["items"].as_array().expect("pre_scan items") {
        match (item.get("path"), item.get("file_hash")) {
            (Some(p), Some(h)) if !item.as_object().is_some_and(|o| o.contains_key("error")) => {
                file_hash.insert(
                    p.as_str().unwrap_or_default().to_string(),
                    h.as_u64().expect("file_hash is u32"),
                );
            }
            _ => errors.push(format!("{item}")),
        }
    }
    assert!(errors.is_empty(), "pre_scan item errors: {errors:?}");

    let mut murmur: HashMap<String, u64> = HashMap::new();
    for item in hashes["items"].as_array().expect("compute_hash items") {
        if let (Some(p), Some(h)) = (item.get("path"), item.get("hash")) {
            murmur.insert(
                p.as_str().unwrap_or_default().to_string(),
                h.as_u64().expect("hash is u32"),
            );
        }
    }

    let mut mismatches: Vec<String> = Vec::new();
    for path in &path_strs {
        let Some(hash) = file_hash.get(path) else {
            mismatches.push(format!("{path}: missing pre_scan file_hash"));
            continue;
        };
        let Some(mhash) = murmur.get(path) else {
            mismatches.push(format!("{path}: missing compute_hash"));
            continue;
        };
        // pre_scan side: SongId formatting of the FileHash.
        let file_id = song_id(*hash as u32);
        // MurmurHash2 side: PowerShell CLI formatting expression.
        let murmur_id = format!("tja{mhash:08x}");
        if file_id != murmur_id {
            mismatches.push(format!("{path}: file_hash={file_id} murmur={murmur_id}"));
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} FileHash/MurmurHash2 mismatch(es):\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}
