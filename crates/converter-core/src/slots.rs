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
//! assigning (it knows the bytes already on disk). This function's
//! signature has no existing-bytes input, so the start slot is treated
//! as empty.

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
