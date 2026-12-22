//! The game's outfit registry, written (alpha 2.4 test, "instant wardrobe"). GAME THREAD ONLY:
//! every routine here calls the game's own code (the every-frame hook, `wears::tick`).
//!
//! The registry (READ, leadstates.md 2): a static manager at `game+0x78aba00`, records of 0x948
//! bytes at `[+0x78aba10]`, their count (u16) at `+0x78aba18`, one per lead, keyed by the
//! character id (Lucia `d058819f`, Jason `072b3ff4`). Each record holds 31 named slots {name,
//! state handle, A, B} (`+0x10` pointer, `+0x18` count) and two current names (`+0x20`, `+0x24`).
//! A lead is dressed from BASE (`3db5f65a`) with the current outfit laid over it.
//!
//! The game's routines used, with what was read of each on 2026-12-20 (`dumpbin /disasm` of
//! game_scarlett_master.exe 1.0.2.1, small ranges):
//!
//! - `0x11d6060(ecx = slot hash) -> al`: binary search of the slot table `[0xab567f8]` (rows of
//!   0x28 bytes, count u16 at `0xab56800`); returns the row's byte `+0x20`, 0 when the slot is
//!   not in the table. No lock. READ. That the byte means "a body-side slot" (hair, skin, body
//!   parts: what BASE holds) is INFERRED (wardrobe-native.md 6; watch.rs calls it "flagged").
//! - `0x65fb0(cl = set, edx = component hash) -> rax`: the component's record in set `cl` of the
//!   registry `[0xab566c0]` (sets of 0x30 bytes), 0 if none. The component's SLOT is the dword at
//!   `+0x18` of that record: READ in `0x3eb11f0` (the script command "slot of a component") and in
//!   `0x1ad8ab0` (remove the pieces of a slot), both with set 0.
//! - `0x27a5390(ecx = handle) -> al`: "is a raw, editable state": composer lock `0x7895ab8`,
//!   ENTRY_OF, 1 when the entry exists, `+0x7c == 0` and `+0x7d == 0`. READ.
//! - `0x1143180(rcx = &handle out, edx = character id, r8d = name)`: the state of (id, name), or
//!   the "no state" value `[0x98f7828]` (low word 0xffff) when the name, id or slot is unknown.
//!   Writes `*rcx`; no lock. READ.
//! - `0x2772710(ecx = name) -> al`: the name's flag byte in the name list `[0x78aba60]` (0 the
//!   player's own, 1 scripted), 0 when unknown. No lock. READ.
//! - `0x27c4bb0(ecx = id, dx = source handle, r8d = name) -> al` STORE: refuses a source whose
//!   low word is 0xffff, an unknown name or id; if the slot's state is raw (`0x27a5390`) and the
//!   SOURCE holds at least one piece, refreshes the side marks for BASE / the name at `+0x24`,
//!   empties the slot and copies the source's pieces in. A source with no pieces: nothing. A slot
//!   that is not raw: `0x27c4d73` -> ADOPT, which would take the source state itself. READ. So:
//!   only into a raw slot, only from a non-empty source (the plan's correction).
//! - `0x27c4da0` / `0x27c4f50 (ecx = id, edx = name, r8d = value)`: set A (`+8`) / B (`+0xc`) of
//!   the slot entry; no lock, nothing told. READ.
//! - `0x27750b0(ecx = handle)` CLEAR: under the composer lock, empties a state with `+0x7c == 0`
//!   and `+0x7b == 1`. READ.
//! - NEW_STATE `0x1ad8d40(&handle, &reused, kind)`, ADD_PIECE `0x1d8e120(&pair, handle, 0, 0)`,
//!   RELEASE `0x1ad8a70(handle)`: as the mod has used them since 0.5 (wears.rs `composer`).
//! - `0x27c6390(ecx = id)`: tells the registry's listeners (`[0x78aba28]`, `[0x78aba24]` of them)
//!   about the lead; what the game's own reset of BASE does after the reset (leadstates.md 4).
//!   Prologue READ; what the listeners do: not read.
//! - `0x2771980(ecx = id, edx = name, r8d = which, r9d = reason)`: sets a current name (`+0x20`
//!   or `+0x24`), cleans the ped, tells the listeners (leadstates.md 3). Head READ today.
//! - `0x27718b0(ecx = id, edx = name, r8b, r9b)`: the game dresses the lead from [BASE, name];
//!   the first byte is the head-gear byte (leadstates.md 3). Not called unless `profile_dress =
//!   registry`; then with 0, 0 (the plan's correction).
//! - The script lock: `lock 0x4b40(rcx = game+0xaad44e0)`, unlock `0x4d9dab0(same)`, as the STORE
//!   script command `0x3e83650` takes it (READ today). Re-entrant (READ, leadstates.md 7).

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use crate::mem;
use crate::profile::{Pieces, BASE_NAME};

static BASE: AtomicUsize = AtomicUsize::new(0);

pub fn set_base(base: usize) {
    BASE.store(base, Relaxed);
}

fn at(rva: usize) -> usize {
    BASE.load(Relaxed) + rva
}

pub const LUCIA_ID: u32 = 0xd058_819f;
pub const JASON_ID: u32 = 0x072b_3ff4;
/// The character id of each lead, by the mod's lead index.
pub const LEAD_IDS: [u32; 2] = [LUCIA_ID, JASON_ID];

const RECORDS: usize = 0x078a_ba10;
const RECORDS_COUNT: usize = 0x078a_ba18;
const RECORD_SIZE: usize = 0x948;
const SCRIPT_LOCK: usize = 0x0aad_44e0;

type Lock = unsafe extern "C" fn(usize);
type HandleOf = unsafe extern "C" fn(*mut u32, u32, u32);
type ByteOf = unsafe extern "C" fn(u32) -> u8;
type ComponentOf = unsafe extern "C" fn(u32, u32) -> u64;
type NewState = unsafe extern "C" fn(*mut u32, *mut u8, u8);
type OnState = unsafe extern "C" fn(u32);
type AddPiece = unsafe extern "C" fn(*const u32, u32, u8, u8) -> u8;
type Store = unsafe extern "C" fn(u32, u32, u32) -> u8;
type SetValue = unsafe extern "C" fn(u32, u32, u32);
type SetCurrent = unsafe extern "C" fn(u32, u32, u32, u32);
type DressFrom = unsafe extern "C" fn(u32, u32, u8, u8);

/// The address of the game's routine at `rva`, as a function of type `T`.
///
/// SAFETY (callers): `T` must be the routine's signature as read above, and it must be called
/// on the game's own thread.
unsafe fn routine<T: Copy>(rva: usize) -> T {
    let address = at(rva);
    unsafe { std::mem::transmute_copy(&address) }
}

/// Runs `f` under the game's script lock, as the script commands do.
pub fn locked<R>(f: impl FnOnce() -> R) -> R {
    // SAFETY: the game's own lock routines with the lock the script commands pass them.
    let (lock, unlock): (Lock, Lock) = unsafe { (routine(0x0000_4b40), routine(0x04d9_dab0)) };
    unsafe { lock(at(SCRIPT_LOCK)) };
    let r = f();
    unsafe { unlock(at(SCRIPT_LOCK)) };
    r
}

/// The address of the record of character `id`, if the registry has it (memory reads only).
pub fn record(id: u32) -> Option<usize> {
    let records = mem::u64(at(RECORDS))? as usize;
    let count = (mem::u32(at(RECORDS_COUNT))? & 0xffff) as usize;
    if records < 0x1_0000 || count > 8 {
        return None;
    }
    (0..count).map(|i| records + i * RECORD_SIZE).find(|r| mem::u32(*r) == Some(id))
}

/// one slot of a record as it stands: name, A, B, and the state's pieces (`None`:
/// the handle names no live state).
#[derive(Clone, Debug)]
pub struct SlotState {
    pub name: u32,
    pub a: u32,
    pub b: u32,
    pub pieces: Option<Pieces>,
}

/// The two current names and the slots of character `id` (memory reads only).
pub fn slots(id: u32) -> Option<([u32; 2], Vec<SlotState>)> {
    let rec = record(id)?;
    let current = [mem::u32(rec + 0x20)?, mem::u32(rec + 0x24)?];
    let at_slots = mem::u64(rec + 0x10)? as usize;
    let count = (mem::u32(rec + 0x18)? & 0xffff) as usize;
    if count > 64 {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let e = at_slots + i * 16;
        let (name, handle, a, b) = (mem::u32(e)?, mem::u32(e + 4)?, mem::u32(e + 8)?, mem::u32(e + 12)?);
        out.push(SlotState { name, a, b, pieces: crate::watch::state_pieces(handle) });
    }
    Some((current, out))
}

/// The pieces of BASE of `id` now, for the log: the first `n` as text, and how many there are.
#[allow(dead_code)]
pub fn base_text(id: u32, n: usize) -> String {
    match slots(id).and_then(|(_, s)| s.into_iter().find(|s| s.name == BASE_NAME)).and_then(|s| s.pieces) {
        Some(p) => format!("{} pieces: {}", p.len(), p.iter().take(n).map(|(c, v)| format!("{c:08x}:{v:08x}")).collect::<Vec<_>>().join(" ")),
        None => "not readable".to_string(),
    }
}

/// The flag byte of an outfit name (0: the player's own; else a scripted, mission outfit).
pub fn name_flag(name: u32) -> u8 {
    // SAFETY: as read above; game thread.
    unsafe { routine::<ByteOf>(0x0277_2710)(name) }
}

/// The slot of a component (`None`: not a component the game knows in set 0).
pub fn slot_of(component: u32) -> Option<u32> {
    if component == 0 {
        return None;
    }
    // SAFETY: as read above (`0x3eb11f0` calls it the same way); game thread.
    let record = unsafe { routine::<ComponentOf>(0x0006_5fb0)(0, component) } as usize;
    if record < 0x1_0000 {
        return None;
    }
    mem::u32(record + 0x18).filter(|s| *s != 0)
}

/// The slot flag of a component's slot (`None`: the component's slot is not known).
pub fn body_flag(component: u32) -> Option<u8> {
    let slot = slot_of(component)?;
    // SAFETY: as read above; game thread.
    Some(unsafe { routine::<ByteOf>(0x011d_6060)(slot) })
}

/// The state handle of (id, name); `None` for the "no state" value.
pub fn handle(id: u32, name: u32) -> Option<u32> {
    let mut h = 0xffff_ffffu32;
    // SAFETY: as read above; game thread; the out value is ours.
    unsafe { routine::<HandleOf>(0x0114_3180)(&mut h, id, name) };
    (h & 0xffff != 0xffff).then_some(h)
}

pub fn is_raw(handle: u32) -> bool {
    // SAFETY: as read above; game thread.
    unsafe { routine::<ByteOf>(0x027a_5390)(handle) != 0 }
}

/// Writes `pieces` into the slot `name` of character `id` with the game's own STORE, under the
/// script lock: only into a raw slot and only from a non-empty list (see the module's notes).
/// `Err` says why not, for the log.
pub fn store(id: u32, name: u32, pieces: &[(u32, u32)]) -> Result<(), &'static str> {
    if pieces.is_empty() {
        return Err("nothing to store");
    }
    locked(|| {
        let Some(h) = handle(id, name) else { return Err("no such slot") };
        if !is_raw(h) {
            return Err("not raw, skipped");
        }
        // SAFETY: the game's routines as read above, on the game's thread, under its script
        // lock; the new state is ours from NEW_STATE to RELEASE.
        unsafe {
            let (mut s, mut reused) = (0u32, 0u8);
            routine::<NewState>(0x01ad_8d40)(&mut s, &mut reused, 1);
            if s == 0 || s & 0xffff == 0xffff {
                return Err("no free state");
            }
            // A state handed out again may still hold pieces.
            routine::<OnState>(0x0277_50b0)(s);
            for p in pieces {
                let pair = [p.0, p.1];
                routine::<AddPiece>(0x01d8_e120)(pair.as_ptr(), s, 0, 0);
            }
            let held = crate::watch::state_pieces(s).map_or(0, |p| p.len());
            let done = if held == 0 { 0 } else { routine::<Store>(0x027c_4bb0)(id, s, name) };
            routine::<OnState>(0x01ad_8a70)(s);
            match (held, done) {
                (0, _) => Err("the pieces did not go into the new state"),
                (_, 0) => Err("the game's STORE refused"),
                _ => Ok(()),
            }
        }
    })
}

/// Empties the slot `name` of `id` (CLEAR on its state, if raw) and sets A = B = 0.
pub fn clear(id: u32, name: u32) -> Result<(), &'static str> {
    locked(|| {
        let Some(h) = handle(id, name) else { return Err("no such slot") };
        if !is_raw(h) {
            return Err("not raw, skipped");
        }
        // SAFETY: as read above; game thread, script lock held.
        unsafe {
            routine::<OnState>(0x0277_50b0)(h);
            routine::<SetValue>(0x027c_4da0)(id, name, 0);
            routine::<SetValue>(0x027c_4f50)(id, name, 0);
        }
        Ok(())
    })
}

/// Sets A and B of the slot `name` of `id`.
pub fn set_ab(id: u32, name: u32, a: u32, b: u32) {
    // SAFETY: as read above; game thread.
    locked(|| unsafe {
        routine::<SetValue>(0x027c_4da0)(id, name, a);
        routine::<SetValue>(0x027c_4f50)(id, name, b);
    });
}

/// Sets current name `which` (0: `+0x20`, 1: `+0x24`) of `id`, with reason 1 (what the save's
/// after-load routine passes).
pub fn set_current(id: u32, name: u32, which: u32) {
    // SAFETY: as read above; game thread.
    locked(|| unsafe { routine::<SetCurrent>(0x0277_1980)(id, name, which, 1) });
}

/// Tells the registry's listeners that the lead's BASE changed, as the game's reset does.
pub fn tell_base(id: u32) {
    // SAFETY: as read above; game thread.
    locked(|| unsafe { routine::<OnState>(0x027c_6390)(id) });
}

/// The game dresses the lead from [BASE, name] itself, head-gear byte 0.
pub fn dress_from_registry(id: u32, name: u32) {
    // SAFETY: as read above; game thread.
    locked(|| unsafe { routine::<DressFrom>(0x0277_18b0)(id, name, 0, 0) });
}
