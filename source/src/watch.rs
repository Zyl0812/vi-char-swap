//! Read-only reader for the game's outfit composer states (`0x78a34d4` / `0x78a34d8`),
//! used by `registry` to inspect live outfit slots and verify `STORE` operations.
//! Every memory read goes through `mem` so stale pointers fail safely without faulting.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use crate::mem;

static BASE: AtomicUsize = AtomicUsize::new(0);

fn at(rva: usize) -> usize {
    BASE.load(Relaxed) + rva
}

/// The composer's states: their number, then records of 0x80 bytes.
const STATES_COUNT: usize = 0x078a_34d4;
const STATES: usize = 0x078a_34d8;
const STATE_SIZE: usize = 0x80;

pub type Pieces = Vec<(u32, u32)>;

fn words(address: usize, count: usize) -> Option<Vec<u32>> {
    if address < 0x1_0000 || count == 0 {
        return (count == 0).then(Vec::new);
    }
    let mut b = vec![0u8; count * 4];
    mem::bytes(address, &mut b).then(|| {
        b.chunks_exact(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    })
}

/// Sets the game's base address for `state_pieces`.
pub fn set_base(base: usize) {
    BASE.store(base, Relaxed);
}

/// The pieces of a composer state handle, or `None` when the handle names no live state.
pub fn state_pieces(handle: u32) -> Option<Pieces> {
    let index = (handle & 0xffff) as usize;
    if index >= mem::u32(at(STATES_COUNT))? as usize {
        return None;
    }
    let w = words(at(STATES) + index * STATE_SIZE, STATE_SIZE / 4)?;
    if w[0x78 / 4] & 0xffff != handle >> 16 {
        return None;
    }
    let count = w[0x4c / 4].min(128) as usize;
    let ptr = u64::from(w[0x50 / 4]) | (u64::from(w[0x54 / 4]) << 32);
    let pairs = words(ptr as usize, count * 2)?;
    Some(pairs.chunks_exact(2).map(|c| (c[0], c[1])).collect())
}
