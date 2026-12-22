//! Wardrobe profiles (alpha 2.4 test, "instant wardrobe"): what one lead wore and had saved
//! while playing as one character, kept so that switching away and back gives it back.
//!
//! A profile holds, from the game's outfit registry (`registry`), the lead's BASE slot (body,
//! hair), the two current outfit names and their slots, and every saved-outfit slot of the
//! wardrobe (flag 0, A = `cbe62f7c`). One text file per (lead, character) in the folder
//! `protagonist-swap-wardrobe` beside the DLL, named `<lead>-<character>.txt`. A profile is
//! given back only in the session it was kept in, or in one that started from the same registry
//! (`usable`): never one save's outfits into another save.
//!
//! Everything in this file is plain data and files: no game routine is called here, so all of
//! it can be tested. The game side is in `registry` and `wears::Lead::switched`.
//!
//! Marks: READ = seen in the game's code or a log; INFERRED; GUESS.
//! - READ (wardrobe-native.md 1.3, test 25 log): the wardrobe's saved outfits are flag-0 slots
//!   with A = `cbe62f7c` and B = their place in the list.
//! - READ (leadstates.md 2): BASE is `3db5f65a`; the current names are at record `+0x20/+0x24`.
//! - GUESS: `16962b54` is the slot of things carried for a moment (bags), `1868c65d` the slot of
//!   body armour (both named in the plan, not re-checked here).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub type Pieces = Vec<(u32, u32)>;

/// The name of a lead's BASE slot (READ: `0x2772700` returns it).
pub const BASE_NAME: u32 = 0x3db5_f65a;
/// Value A of a slot the wardrobe lists as a saved outfit (READ in a log, meaning INFERRED).
pub const SAVED_TAG: u32 = 0xcbe6_2f7c;
/// A slot whose pieces are left out of a captured current outfit (GUESS: carried items).
pub const TRANSIENT_SLOT: u32 = 0x1696_2b54;
/// A slot whose pieces go along from the outgoing character to the incoming (GUESS: armour).
pub const ARMOUR_SLOT: u32 = 0x1868_c65d;

const VERSION: u32 = 1;

/// One named slot of a lead's registry record, as kept in a profile.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SavedSlot {
    pub name: u32,
    pub a: u32,
    pub b: u32,
    pub pieces: Pieces,
}

/// What one lead wore and had saved as one character.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Profile {
    /// "lucia" or "jason".
    pub lead: String,
    /// The character's id as the F5 picker has it ("vicki", "lucia" for Lucia herself, ...).
    pub character: String,
    /// The two current outfit names (record `+0x20`, `+0x24`).
    pub current: [u32; 2],
    /// BASE, the current slots and the saved outfits, each once.
    pub slots: Vec<SavedSlot>,
    /// The fingerprint of the registry when the session it was kept in started (`fingerprint`;
    /// 0: not known): a profile is given back in a later session only if that session started
    /// from the same registry, so one save's outfits never go into another save (review 1).
    pub save: u64,
    /// The session it was kept in (memory only; 0 for one read from a file).
    pub session: u64,
}

impl Profile {
    pub fn slot(&self, name: u32) -> Option<&SavedSlot> {
        self.slots.iter().find(|s| s.name == name)
    }

    pub fn base(&self) -> Option<&SavedSlot> {
        self.slot(BASE_NAME)
    }

    /// The saved outfits of the wardrobe (A = `cbe62f7c`), not BASE.
    pub fn saved(&self) -> impl Iterator<Item = &SavedSlot> {
        self.slots.iter().filter(|s| s.a == SAVED_TAG && s.name != BASE_NAME)
    }

    /// Adds a slot, or replaces the one of that name.
    pub fn put(&mut self, slot: SavedSlot) {
        match self.slots.iter_mut().find(|s| s.name == slot.name) {
            Some(there) => *there = slot,
            None => self.slots.push(slot),
        }
    }

    /// The file's text.
    pub fn to_text(&self) -> String {
        let mut t = String::new();
        t.push_str("; Protagonist Swap wardrobe profile: what this lead wore and had saved as this character.\r\n");
        t.push_str("; Written by the mod at a character switch. slot = name A B | component:variant ...\r\n");
        t.push_str(&format!("version = {VERSION}\r\nlead = {}\r\ncharacter = {}\r\n", self.lead, self.character));
        t.push_str(&format!("current = {:08x} {:08x}\r\n", self.current[0], self.current[1]));
        t.push_str(&format!("save = {:016x}\r\n", self.save));
        for s in &self.slots {
            let pieces: Vec<String> = s.pieces.iter().map(|(c, v)| format!("{c:08x}:{v:08x}")).collect();
            t.push_str(&format!("slot = {:08x} {:08x} {:08x} | {}\r\n", s.name, s.a, s.b, pieces.join(" ")));
        }
        t
    }

    /// A profile from a file's text; `None` when it is not one of this version or lacks the lead,
    /// the character or the current names. A slot line that cannot be read is left out.
    pub fn from_text(text: &str) -> Option<Profile> {
        let mut p = Profile::default();
        let (mut version, mut current) = (None, None);
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with(';') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            match k.as_str() {
                "version" => version = v.parse::<u32>().ok(),
                "lead" => p.lead = v.to_ascii_lowercase(),
                "character" => p.character = v.to_ascii_lowercase(),
                "current" => {
                    let w: Vec<u32> = v.split_whitespace().filter_map(hex).collect();
                    if w.len() == 2 {
                        current = Some([w[0], w[1]]);
                    }
                }
                "save" => p.save = u64::from_str_radix(v.strip_prefix("0x").unwrap_or(v), 16).unwrap_or(0),
                "slot" => {
                    if let Some(slot) = slot_line(v) {
                        p.put(slot);
                    }
                }
                _ => {}
            }
        }
        if version != Some(VERSION) || p.lead.is_empty() || p.character.is_empty() {
            return None;
        }
        p.current = current?;
        Some(p)
    }
}

fn hex(w: &str) -> Option<u32> {
    let w = w.trim();
    let w = w.strip_prefix("0x").unwrap_or(w);
    if w.is_empty() || w.len() > 8 {
        return None;
    }
    u32::from_str_radix(w, 16).ok()
}

/// `name A B | c:v c:v ...`; `None` if any part cannot be read.
fn slot_line(v: &str) -> Option<SavedSlot> {
    let (head, list) = v.split_once('|').unwrap_or((v, ""));
    let w: Vec<&str> = head.split_whitespace().collect();
    if w.len() != 3 {
        return None;
    }
    let (name, a, b) = (hex(w[0])?, hex(w[1])?, hex(w[2])?);
    if name == 0 {
        return None;
    }
    let mut pieces = Pieces::new();
    for pair in list.split_whitespace() {
        let (c, v) = pair.split_once(':')?;
        pieces.push((hex(c)?, hex(v)?));
    }
    if pieces.len() > 255 {
        return None;
    }
    Some(SavedSlot { name, a, b, pieces })
}

/// The file's name for a (lead, character): only letters, digits, `_` and `-`.
pub fn file_name(lead: &str, character: &str) -> String {
    let clean = |s: &str| -> String { s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c.to_ascii_lowercase() } else { '_' }).collect() };
    format!("{}-{}.txt", clean(lead), clean(character))
}

/// A body/clothes split of a look's pieces: by the flag of each piece's slot (`flag_of` gives
/// `None` when the piece's slot is not known). Pieces of unknown slot go with the body: BASE is
/// laid first and the current outfit over it by slot (READ leadstates.md 7), so a piece in BASE
/// still shows unless the clothes have that slot.
#[derive(Debug, PartialEq, Default)]
pub struct Split {
    pub body: Pieces,
    pub clothes: Pieces,
    pub unknown: usize,
}

impl Split {
    /// Whether the split looks like the slot flag is what it is taken to be: some pieces each way.
    pub fn usable(&self) -> bool {
        !self.body.is_empty() && !self.clothes.is_empty()
    }
}

pub fn split(pieces: &[(u32, u32)], flag_of: impl Fn(u32) -> Option<u8>) -> Split {
    let mut s = Split::default();
    for p in pieces {
        match flag_of(p.0) {
            Some(0) => s.clothes.push(*p),
            Some(_) => s.body.push(*p),
            None => {
                s.unknown += 1;
                s.body.push(*p);
            }
        }
    }
    s
}

/// `pieces` without those of slot `slot` (`slot_of`: a piece's slot, `None` if not known; an
/// unknown one is kept).
pub fn without_slot(pieces: &[(u32, u32)], slot: u32, slot_of: impl Fn(u32) -> Option<u32>) -> Pieces {
    pieces.iter().filter(|p| slot_of(p.0) != Some(slot)).copied().collect()
}

/// `into` with the pieces of slot `slot` taken from `from` (when `from` has any): the outgoing
/// character's body armour onto the incoming one (GUESS that this is wanted).
pub fn carry_slot(from: &[(u32, u32)], into: &[(u32, u32)], slot: u32, slot_of: impl Fn(u32) -> Option<u32>) -> Pieces {
    let carried: Pieces = from.iter().filter(|p| slot_of(p.0) == Some(slot)).copied().collect();
    if carried.is_empty() {
        return into.to_vec();
    }
    let mut out: Pieces = into.iter().filter(|p| slot_of(p.0) != Some(slot)).copied().collect();
    for p in carried {
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// A slot of a lead's record as it stands now, for `may_write`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlotNow {
    /// The name's flag byte (`0x2772710`): 0 the player's own, else scripted (mission outfits).
    pub flag: u8,
    pub a: u32,
    pub b: u32,
    pub pieces: usize,
}

/// A slot as it was when the session started (the game's presets, the save's outfits).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PresetNote {
    pub name: u32,
    pub flag: u8,
    pub a: u32,
    pub b: u32,
    pub pieces: usize,
}

/// Whether the mod may write the slot `name` (fill it, or empty it), as the plan allows:
/// BASE; a current outfit name that is not scripted; a flag-0 slot whose A is `cbe62f7c` now
/// (a saved outfit), or an empty flag-0 slot that becomes one by this write and held no preset
/// of the game's at the start of the session. Nothing scripted, ever. `Ok` says why it is
/// allowed, `Err` why not (for the log).
pub fn may_write(name: u32, current: &[u32], now: &SlotNow, a_after: u32, preset: Option<&PresetNote>) -> Result<&'static str, &'static str> {
    if name == BASE_NAME {
        return Ok("BASE");
    }
    if now.flag != 0 {
        return Err("a scripted outfit");
    }
    if current.contains(&name) {
        return Ok("the current outfit");
    }
    if now.a == SAVED_TAG {
        return Ok("a saved outfit");
    }
    let held_preset = preset.is_some_and(|p| p.a != SAVED_TAG && p.pieces > 0);
    if a_after == SAVED_TAG && now.pieces == 0 && !held_preset {
        return Ok("a free slot, now a saved outfit");
    }
    if held_preset {
        return Err("held one of the game's own outfits when the session started");
    }
    Err("not a saved outfit")
}

/// The count of slots and of scripted ones, for the log line `profile: presets noted`.
#[allow(dead_code)]
pub fn presets_counts(notes: &[PresetNote]) -> (usize, usize) {
    (notes.len(), notes.iter().filter(|n| n.flag != 0).count())
}

// ---- The files: kept in memory, written by the mod's own thread ----

/// Profiles known this run (from the files, or captured at a switch).
static KNOWN: Mutex<Vec<Profile>> = Mutex::new(Vec::new());
/// Files to write: (file name, text).
static WRITES: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
static LOADED: Mutex<bool> = Mutex::new(false);
/// The session now (counted from 1; a new one at each load) and the fingerprint of the registry
/// when it started (0 until `note_presets` has read it).
static SESSION: Mutex<(u64, u64)> = Mutex::new((1, 0));

/// A session starts (a load): its fingerprint is not known yet.
pub fn new_session() {
    if let Ok(mut s) = SESSION.lock() {
        *s = (s.0 + 1, 0);
    }
}

/// The fingerprint of the registry as the session started.
pub fn set_fingerprint(fp: u64) {
    if let Ok(mut s) = SESSION.lock() {
        s.1 = fp;
    }
}

/// (session, fingerprint) now.
pub fn session() -> (u64, u64) {
    SESSION.lock().map(|s| *s).unwrap_or((0, 0))
}

/// A fingerprint of the slots of the leads' records (name, A, B and every piece), FNV-1a; never
/// 0. INFERRED: the same save loaded twice gives the same slots, two different saves almost
/// never do. A save made after a switch has other slots, so its profiles are not given back
/// after it is loaded (they stay in the files).
pub fn fingerprint<'a>(slots: impl Iterator<Item = (u32, u32, u32, &'a [(u32, u32)])>) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |w: u32| {
        for b in w.to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for (name, a, b, pieces) in slots {
        eat(name);
        eat(a);
        eat(b);
        eat(pieces.len() as u32);
        for (c, v) in pieces {
            eat(*c);
            eat(*v);
        }
    }
    h.max(1)
}

/// Whether profile `p` may be given back in the session `now` (session, fingerprint): kept in
/// this session, or kept in a session that started from the same registry.
pub fn usable(p: &Profile, now: (u64, u64)) -> bool {
    (p.session != 0 && p.session == now.0) || (p.save != 0 && p.save == now.1)
}

/// The folder beside the DLL.
pub fn folder() -> Option<PathBuf> {
    crate::SELF_PATH.get().map(|p| p.with_file_name("protagonist-swap-wardrobe"))
}

/// Keeps a profile (replacing the one of the same lead and character) and queues its file; it
/// is marked with the session now and its fingerprint. Touches memory only: safe on the game's
/// thread.
pub fn remember(mut p: Profile) {
    (p.session, p.save) = session();
    let name = file_name(&p.lead, &p.character);
    let text = p.to_text();
    if let Ok(mut known) = KNOWN.lock() {
        known.retain(|k| !(k.lead == p.lead && k.character == p.character));
        known.push(p);
    }
    if let Ok(mut w) = WRITES.lock() {
        w.retain(|x| x.0 != name);
        w.push((name, text));
    }
}

/// The profile of a (lead, character), if one is known and belongs to this save (`usable`).
pub fn recall(lead: &str, character: &str) -> Option<Profile> {
    let now = session();
    KNOWN.lock().ok()?.iter().find(|k| k.lead == lead && k.character == character && usable(k, now)).cloned()
}

/// Whether a profile of a (lead, character) is known but kept with another save (for the log).
#[allow(dead_code)]
pub fn other_save(lead: &str, character: &str) -> bool {
    let now = session();
    KNOWN.lock().is_ok_and(|k| k.iter().any(|k| k.lead == lead && k.character == character && !usable(k, now)))
}

/// Whether the files have been read into memory yet.
#[allow(dead_code)]
pub fn loaded() -> bool {
    LOADED.lock().map(|l| *l).unwrap_or(false)
}

/// Every profile file in `dir`; files that cannot be read are skipped (with a line each).
pub fn load_dir(dir: &Path) -> (Vec<Profile>, Vec<String>) {
    let (mut out, mut bad) = (Vec::new(), Vec::new());
    let Ok(list) = std::fs::read_dir(dir) else { return (out, bad) };
    for e in list.flatten() {
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some("txt") {
            continue;
        }
        match std::fs::read_to_string(&path).ok().and_then(|t| Profile::from_text(&t)) {
            Some(p) => out.push(p),
            None => bad.push(path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
        }
    }
    (out, bad)
}

/// Writes one file: to `<name>.new`, the one there kept as `<name>.bak`, then put in place.
pub fn write_file(dir: &Path, name: &str, text: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(name);
    let tmp = dir.join(format!("{name}.new"));
    std::fs::write(&tmp, text)?;
    if path.exists() {
        let _ = std::fs::copy(&path, dir.join(format!("{name}.bak")));
    }
    std::fs::rename(&tmp, &path)
}

/// From the mod's own thread, once a second: the files are read in once (a profile captured
/// meanwhile is not replaced), then the queued files are written.
pub fn worker_tick() {
    let Some(dir) = folder() else { return };
    let first = LOADED.lock().map(|mut l| !std::mem::replace(&mut *l, true)).unwrap_or(false);
    if first {
        let (found, bad) = load_dir(&dir);
        let n = found.len();
        if let Ok(mut known) = KNOWN.lock() {
            for p in found {
                if !known.iter().any(|k| k.lead == p.lead && k.character == p.character) {
                    known.push(p);
                }
            }
        }
        crate::log(&format!("profile: {n} profile files read from {}{}", dir.display(), if bad.is_empty() { String::new() } else { format!("; not read: {}", bad.join(", ")) }));
    }
    let queued = WRITES.lock().map(|mut w| std::mem::take(&mut *w)).unwrap_or_default();
    for (name, text) in queued {
        match write_file(&dir, &name, &text) {
            Ok(()) => crate::log(&format!("profile: {name} written")),
            Err(e) => crate::log(&format!("profile: {name} could NOT be written ({e})")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Profile {
        Profile {
            lead: "lucia".into(),
            character: "vicki".into(),
            current: [0x9d26_590d, 0x9d26_590d],
            slots: vec![
                SavedSlot { name: BASE_NAME, a: 0, b: 0, pieces: vec![(0xc370_5dc9, 0x44e2_1c90), (0x614a_8cef, 0x44e2_1c90)] },
                SavedSlot { name: 0x9d26_590d, a: 0, b: 0, pieces: vec![(0x6539_db49, 0)] },
                SavedSlot { name: 0xe251_a9c6, a: SAVED_TAG, b: 0, pieces: vec![(0xdc09_f658, 0x1e2f_0834), (0x0739_3e68, 0x44e2_1c90)] },
                SavedSlot { name: 0xfd37_5f91, a: SAVED_TAG, b: 1, pieces: vec![] },
            ],
            save: 0,
            session: 0,
        }
    }

    #[test]
    fn a_profile_reads_back_as_written() {
        let p = sample();
        let text = p.to_text();
        assert!(text.contains("slot = 3db5f65a 00000000 00000000 | c3705dc9:44e21c90 614a8cef:44e21c90\r\n"), "{text}");
        assert!(text.contains("slot = fd375f91 cbe62f7c 00000001 | \r\n"), "{text}");
        assert_eq!(Profile::from_text(&text), Some(p.clone()));
        // Also with plain newlines and the hex as a person might type it.
        let typed = text.replace("\r\n", "\n").replace("e251a9c6", "0xE251A9C6");
        assert_eq!(Profile::from_text(&typed), Some(p));
    }

    #[test]
    fn a_profile_that_is_not_one_is_not_taken() {
        assert_eq!(Profile::from_text(""), None);
        let good = sample().to_text();
        assert_eq!(Profile::from_text(&good.replace("version = 1", "version = 2")), None);
        assert_eq!(Profile::from_text(&good.replace("lead = lucia\r\n", "")), None);
        assert_eq!(Profile::from_text(&good.replace("current = 9d26590d 9d26590d", "current = 9d26590d")), None);
        // A slot line that cannot be read is left out, the rest is kept.
        let one_bad = good.replace("slot = e251a9c6 cbe62f7c 00000000 | dc09f658:1e2f0834", "slot = e251a9c6 cbe62f7c 00000000 | dc09f658-1e2f0834");
        let p = Profile::from_text(&one_bad).unwrap();
        assert_eq!(p.slots.len(), 3);
        assert!(p.slot(0xe251_a9c6).is_none());
        assert!(Profile::from_text(&good.replace("slot = fd375f91 cbe62f7c 00000001", "slot = fd375f91 cbe62f7c")).unwrap().slot(0xfd37_5f91).is_none());
        // Too long a word is not a hash.
        assert!(Profile::from_text(&good.replace("614a8cef:44e21c90", "614a8cef0:44e21c90")).unwrap().base().is_none());
    }

    #[test]
    fn saved_outfits_and_base() {
        let p = sample();
        assert_eq!(p.base().unwrap().pieces.len(), 2);
        let saved: Vec<u32> = p.saved().map(|s| s.name).collect();
        assert_eq!(saved, vec![0xe251_a9c6, 0xfd37_5f91]);
        let mut q = p.clone();
        q.put(SavedSlot { name: 0xe251_a9c6, a: 0, b: 0, pieces: vec![] });
        assert_eq!(q.slots.len(), 4);
        assert_eq!(q.saved().count(), 1);
    }

    #[test]
    fn file_names_are_plain() {
        assert_eq!(file_name("lucia", "vicki"), "lucia-vicki.txt");
        assert_eq!(file_name("Jason", "cs_drequan"), "jason-cs_drequan.txt");
        assert_eq!(file_name("lucia", "../x y"), "lucia-___x_y.txt");
    }

    #[test]
    fn body_and_clothes_by_slot_flag() {
        let pieces = [(1, 0), (2, 0), (3, 0), (4, 0)];
        let s = split(&pieces, |c| match c {
            1 | 2 => Some(1),
            3 => Some(0),
            _ => None,
        });
        assert_eq!(s.body, vec![(1, 0), (2, 0), (4, 0)]);
        assert_eq!(s.clothes, vec![(3, 0)]);
        assert_eq!(s.unknown, 1);
        assert!(s.usable());
        // Every piece one way, or no slot known: the flag is not what it is taken to be.
        assert!(!split(&pieces, |_| Some(0)).usable());
        assert!(!split(&pieces, |_| Some(1)).usable());
        assert!(!split(&pieces, |_| None).usable());
        assert!(!split(&[], |_| Some(0)).usable());
    }

    #[test]
    fn carried_items_and_armour() {
        let slot_of = |c: u32| match c {
            10 => Some(TRANSIENT_SLOT),
            20 | 21 => Some(ARMOUR_SLOT),
            99 => None,
            _ => Some(7),
        };
        assert_eq!(without_slot(&[(1, 0), (10, 5), (99, 0)], TRANSIENT_SLOT, slot_of), vec![(1, 0), (99, 0)]);
        // The outgoing armour replaces the incoming one; with none, the incoming stays as it is.
        assert_eq!(carry_slot(&[(1, 0), (20, 3)], &[(2, 0), (21, 0)], ARMOUR_SLOT, slot_of), vec![(2, 0), (20, 3)]);
        assert_eq!(carry_slot(&[(1, 0)], &[(2, 0), (21, 0)], ARMOUR_SLOT, slot_of), vec![(2, 0), (21, 0)]);
        assert_eq!(carry_slot(&[(20, 3)], &[(20, 3)], ARMOUR_SLOT, slot_of), vec![(20, 3)]);
    }

    #[test]
    fn what_may_be_written() {
        let cur = [0x9d26_590d, 0x9d26_590d];
        let own = |a: u32, pieces: usize| SlotNow { flag: 0, a, b: 0, pieces };
        let scripted = SlotNow { flag: 1, a: 0, b: 0, pieces: 3 };
        assert!(may_write(BASE_NAME, &cur, &scripted, 0, None).is_ok());
        assert!(may_write(0x89db_5aec, &cur, &scripted, SAVED_TAG, None).is_err());
        // A scripted name is never written, also as the current one (a mission's outfit).
        assert!(may_write(0x89db_5aec, &[0x89db_5aec], &scripted, 0, None).is_err());
        assert!(may_write(0x9d26_590d, &cur, &own(0, 6), 0, None).is_ok());
        assert!(may_write(0xe251_a9c6, &cur, &own(SAVED_TAG, 6), 0, None).is_ok());
        assert!(may_write(0xe251_a9c6, &cur, &own(SAVED_TAG, 6), SAVED_TAG, None).is_ok());
        // An empty flag-0 slot becoming a saved outfit: yes, unless it held a preset at the start.
        assert!(may_write(0xfefd_631d, &cur, &own(0, 0), SAVED_TAG, None).is_ok());
        let preset = PresetNote { name: 0xfefd_631d, flag: 0, a: 0, b: 0, pieces: 5 };
        assert!(may_write(0xfefd_631d, &cur, &own(0, 0), SAVED_TAG, Some(&preset)).is_err());
        let was_saved = PresetNote { a: SAVED_TAG, ..preset };
        assert!(may_write(0xfefd_631d, &cur, &own(0, 0), SAVED_TAG, Some(&was_saved)).is_ok());
        // A flag-0 slot of the game's (A not cbe62f7c) holding pieces: never.
        assert!(may_write(0xebb9_51c3, &cur, &own(0, 4), SAVED_TAG, None).is_err());
        assert!(may_write(0xebb9_51c3, &cur, &own(0, 0), 0, None).is_err());
        assert_eq!(presets_counts(&[preset, PresetNote { flag: 1, ..preset }]), (2, 1));
    }

    #[test]
    fn files_are_written_kept_and_read() {
        let dir = std::env::temp_dir().join(format!("pswap-test-{}-profiles", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = sample();
        let name = file_name(&p.lead, &p.character);
        write_file(&dir, &name, &p.to_text()).unwrap();
        let mut q = p.clone();
        q.current = [0xebb9_51c3, 0x9d26_590d];
        write_file(&dir, &name, &q.to_text()).unwrap();
        std::fs::write(dir.join("broken.txt"), "nothing here").unwrap();
        std::fs::write(dir.join("notes.md"), "not a profile").unwrap();
        let (found, bad) = load_dir(&dir);
        assert_eq!(found, vec![q]);
        assert_eq!(bad, vec!["broken.txt".to_string()]);
        // The one before is kept as .bak, and no .new is left.
        assert_eq!(Profile::from_text(&std::fs::read_to_string(dir.join(format!("{name}.bak"))).unwrap()), Some(p));
        assert!(!dir.join(format!("{name}.new")).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn profiles_go_back_only_into_their_own_save() {
        let mut p = sample();
        // Kept in session 3, which started from registry 0xabc.
        (p.session, p.save) = (3, 0xabc);
        assert!(usable(&p, (3, 0)));
        assert!(usable(&p, (3, 0x999)));
        // A later session: only from the same registry (the same save loaded again).
        assert!(usable(&p, (4, 0xabc)));
        assert!(!usable(&p, (4, 0x999)));
        assert!(!usable(&p, (4, 0)));
        // Read from a file: session 0 never counts, nor does an unknown fingerprint.
        let mut f = Profile::from_text(&p.to_text()).unwrap();
        assert_eq!((f.session, f.save), (0, 0xabc));
        assert!(usable(&f, (1, 0xabc)) && !usable(&f, (0, 0)) && !usable(&f, (1, 0x999)));
        f.save = 0;
        assert!(!usable(&f, (0, 0)) && !usable(&f, (5, 0)));
        // An old file without the line: save 0.
        assert_eq!(Profile::from_text(&sample().to_text().replace("save = 0000000000000000\r\n", "")).map(|p| p.save), Some(0));
    }

    #[test]
    fn fingerprints() {
        let a: Pieces = vec![(1, 2), (3, 4)];
        let b: Pieces = vec![(1, 2), (3, 5)];
        let fa = fingerprint([(10, 0, 0, a.as_slice())].into_iter());
        assert_eq!(fa, fingerprint([(10, 0, 0, a.as_slice())].into_iter()));
        assert_ne!(fa, fingerprint([(10, 0, 0, b.as_slice())].into_iter()));
        assert_ne!(fa, fingerprint([(10, SAVED_TAG, 0, a.as_slice())].into_iter()));
        assert_ne!(fingerprint(std::iter::empty()), 0);
    }

    #[test]
    fn remembered_and_recalled() {
        let mut p = sample();
        p.character = "test-only-recall".into();
        remember(p.clone());
        let mut q = p.clone();
        q.current = [1, 2];
        remember(q.clone());
        (q.session, q.save) = session();
        assert_eq!(recall("lucia", "test-only-recall"), Some(q));
        assert_eq!(recall("jason", "test-only-recall"), None);
        assert!(!other_save("lucia", "test-only-recall"));
        let queued = WRITES.lock().unwrap().iter().filter(|w| w.0 == "lucia-test-only-recall.txt").count();
        assert_eq!(queued, 1);
    }
}
