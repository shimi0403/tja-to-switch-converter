//! SDCache slot allocation, port of the slot logic in
//! `tja_to_switch.ps1` (initial slot scan 545-552, per-bundle rollover
//! 758-765).
//!
//! Bundles are packed greedily into the current slot. A bundle rolls to
//! the next slot only when the current slot already holds bytes
//! (`slotBytes > 0` guard), so a single bundle larger than the cap still
//! lands alone in an empty slot. Slots run 1..=98; needing slot 99 is an
//! error, never a wrap.
//!
//! The PowerShell script also skips over pre-existing full slots before
//! assigning (it knows the bytes already on disk). [`allocate`] treats
//! the start slot as empty; [`allocate_with_initial_used`] takes the
//! bytes already on disk per slot (the incremental-run case,
//! `tja_to_switch.ps1:518-552,758-765`) and mirrors the script exactly,
//! including the initial skip of slots already at/over the cap.

use std::collections::HashMap;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotError {
    /// Start slot outside 1..=98 (tja_to_switch.ps1:44-46).
    InvalidStart(u32),
    /// `cap_mb * 1024 * 1024` overflowed u64.
    InvalidCap(u64),
    /// A bundle would need slot 99 or beyond.
    Overflow,
}

impl fmt::Display for SlotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SlotError::InvalidStart(s) => {
                write!(f, "start cache slot must be between 1 and 98 (got {s})")
            }
            SlotError::InvalidCap(c) => write!(f, "slot cap {c} MB is too large"),
            SlotError::Overflow => f.write_str("exceeded maximum SDCache slot 0098"),
        }
    }
}

impl std::error::Error for SlotError {}

pub fn allocate(bundle_sizes: &[u64], cap_mb: u64, start: u32) -> Result<Vec<u32>, SlotError> {
    if !(1..=98).contains(&start) {
        return Err(SlotError::InvalidStart(start));
    }
    let cap = cap_mb
        .checked_mul(1024 * 1024)
        .ok_or(SlotError::InvalidCap(cap_mb))?;

    let mut slots = Vec::with_capacity(bundle_sizes.len());
    let mut current = start;
    let mut used: u64 = 0;
    for &size in bundle_sizes {
        while used > 0 && used.checked_add(size).is_none_or(|sum| sum > cap) {
            current += 1;
            if current > 98 {
                return Err(SlotError::Overflow);
            }
            used = 0;
        }
        slots.push(current);
        used = used.saturating_add(size);
    }
    Ok(slots)
}

/// Like [`allocate`], but `initial_used` carries the bytes already on
/// disk per slot (incremental runs, `tja_to_switch.ps1:518-552`).
/// Duplicate slot entries: last wins (the script's map assignment).
/// Entries for slots above 98 are ignored, as in the script.
///
/// Faithful to the script's two steps: first skip forward while the
/// current slot is already at/over the cap (`>=`, lines 548-552), then
/// per bundle roll while the slot holds bytes and adding would exceed
/// the cap (lines 758-765) — so a bundle larger than the cap lands
/// alone in an empty slot. With `cap_mb == 0` the initial skip always
/// runs to slot 99 and errors, exactly as the script throws.
pub fn allocate_with_initial_used(
    bundle_sizes: &[u64],
    cap_mb: u64,
    start: u32,
    initial_used: &[(u32, u64)],
) -> Result<Vec<u32>, SlotError> {
    if !(1..=98).contains(&start) {
        return Err(SlotError::InvalidStart(start));
    }
    let cap = cap_mb
        .checked_mul(1024 * 1024)
        .ok_or(SlotError::InvalidCap(cap_mb))?;

    let mut used_map: HashMap<u32, u64> = HashMap::new();
    for &(slot, used) in initial_used {
        if slot <= 98 {
            used_map.insert(slot, used);
        }
    }

    let mut current = start;
    used_map.entry(current).or_insert(0);
    while used_map.get(&current).copied().unwrap_or(0) >= cap {
        current += 1;
        if current > 98 {
            return Err(SlotError::Overflow);
        }
        used_map.entry(current).or_insert(0);
    }

    let mut slots = Vec::with_capacity(bundle_sizes.len());
    let mut used = used_map.get(&current).copied().unwrap_or(0);
    for &size in bundle_sizes {
        while used > 0 && used.checked_add(size).is_none_or(|sum| sum > cap) {
            current += 1;
            if current > 98 {
                return Err(SlotError::Overflow);
            }
            used = used_map.get(&current).copied().unwrap_or(0);
        }
        slots.push(current);
        used = used.saturating_add(size);
        used_map.insert(current, used);
    }
    Ok(slots)
}
