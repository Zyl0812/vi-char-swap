//! "A lead wears": a lead (Lucia or Jason) stays who they are (model, animations, phone, story
//! state) and is dressed in another character's look. Ported from the Vicky mod's
//! `playermodel.rs` (alpha 3.2), the part the released mod uses, and widened from "Lucia wears
//! cs_vicki" to either lead and any character of `settings::roster`. Game build 1.0.2.1;
//! addresses are offsets from the image's base (RVAs from the preferred base 0x140000000).
//!
//! Wherever a ped of a lead's model is dressed (`+0x2778520` dresses one that exists,
//! `+0xdc3fb0` builds one dressed), the appearance handed over is replaced by the other
//! character's look. The look's files are asked for with `+0x5bafa20`, again in every session.
//! A change of the character, of the look, or of the mod on/off asks the game to dress the
//! player at once through `+0x19e4e60`; that happens on the game's own thread, in the
//! every-frame hook.
//!
//! The wardrobe switch of each lead lets the game's own composed outfits through, but never
//! one with no body in it (the guard in `worn`). Lucia's only, as in the Vicky mod: AUTO (an
//! outfit with her own body is replaced), and the way back when the mod is off (a composed
//! outfit that holds none of her own body is replaced by her own default look). For Jason
//! nothing is done when he wears no character.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};

use crate::hook::{self, Patch, Regs};
use crate::look_items;
use crate::mem;
use crate::settings::{self, Wardrobe};
use crate::zrox;

fn say(text: std::fmt::Arguments) {
    crate::log(&text.to_string());
}

/// Where the game keeps its models: a key-to-number map and the models' records.
const MAP_COUNT: usize = 0x076d_5cd4;
const MAP_BUCKETS: usize = 0x076d_5cd8;
const IN_USE: usize = 0x076d_5cc0;
const RECORDS: usize = 0x076d_5c98;
const STRIDE: usize = 0x076d_5ca0;
const BUCKET: usize = 0x58;
const NO_MODEL: u32 = 0x3f_ffff;

const LOCAL_PLAYER: usize = 0x0ab5_6e38;
const PED_POOL: usize = 0x0abb_6918;
const ENT_KIND_OFF: usize = 0x30;
const MI_KEY64_OFF: usize = 0x60;
/// The make-the-player routine: `push rsi; push rdi; push rbx; sub rsp, 0x1c0`.
const CREATE_PLAYER: usize = 0x0267_38d0;
const CREATE_PLAYER_PROLOGUE: [u8; 10] = [0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0xC0, 0x01, 0x00, 0x00];
const APPLY_OUTFIT: usize = 0x0277_8520;
const APPLY_OUTFIT_PROLOGUE: [u8; 19] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x08, 0x01, 0x00, 0x00];
const BUILD_PED: usize = 0x00dc_3fb0;
const BUILD_PED_PROLOGUE: [u8; 14] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x60];
/// The call of the dress routine in the game's wrapper `+0x19e4e60`.
const WRAPPER_DRESS_SITE: usize = 0x019e_4ec8;
/// The game's every-frame removal of peds: `call +0xc4ce10` at `+0x21f1fe4`.
const EVERY_FRAME_SITE: usize = 0x021f_1fe4;
const EVERY_FRAME_TARGET: usize = 0x00c4_ce10;
const DEFAULT_LOOK: usize = 0x05b5_6080;
const LOAD_LOOK: usize = 0x05ba_fa20;
const OUTFIT_RECORD_OF: usize = 0x0277_8940;
const DRESS: usize = 0x019e_4e60;
/// Where a model record keeps the hash its outfits are filed under.
const RECORD_WARDROBE: usize = 0x21c;
/// A character has at most this many looks, as far as is looked.
const MOST_LOOKS: usize = 128;

/// Vicki, and her base skin: one look more than the game gives her (number 15, after her 0 to
/// 14), made of her last look without its clothes and without her lipstick layer. The Vicky
/// mod's Darner builds had it in the place of look 14 by a rule on her outfit file as it was
/// read (alpha 1 to 3.2); a DLL cannot sit there, and the user wants look 14 left as the game
/// has it. So the look is put together by the game's own composer, as its wardrobe makes one.
/// The four: the bottoms `5981b546` and `54451fcd`, the mesh shrug `11a1bdcf`, the heels
/// `b9871841`. NOT `4ddc4266`: the Darner builds' rule switched it off too ("her lipstick
/// layer", for a pale patch on the upper lip), and test 1 of 2026-12-06 left it out: the
/// colour on her nipples and between her legs was gone with it (the user; look 14 with the
/// piece, on the same CNF 1.2.0, has the colour and clean lips). It is the colour layer of
/// those places as well as of the lips, as the first reading of 2026-12-02 had it ("the
/// chest's surface"), and the version the user chose then (test E) kept it.
const VICKI_KEY: u64 = 0x6307_3d1e_e4a0_783a;
const BASE_SKIN_OFF: [u32; 4] = [0x5981_b546, 0x5445_1fcd, 0x11a1_bdcf, 0xb987_1841];
/// Mandy, and her base skin, made the same way (look number 9, after her 0 to 8): her first look
/// without its clothes. Six of the seven are garments in the Z-ROX tables; `9a933fc0` is in none,
/// but comes and goes with those six (log of 2026-12-15 08:01:43, an outfit of these clothes with
/// no body) and is not among the pieces all her looks share. 32 of 39 pieces are left: her head,
/// body, skin, hair, make-up and nails.
const MANDY_KEY: u64 = 0x9546_0bfd_b390_7738;
const MANDY_SKIN_OFF: [u32; 7] = [
    0xf7b4_7268, 0xbcb9_eef9, 0x4c86_26cc, 0x2bef_8f94, 0x00f9_06ae, 0xe043_fc8f, 0x9a93_3fc0,
];
/// The parts of Lucia's person the game puts into an outfit of the save before the worn look's
/// files are there (the same thirteen in all three such outfits of 2026-12-15, with clothes or
/// with none): never clothes, never the player's choice for the character.
const LUCIA_PARTS: [u32; 13] = [
    0x3f39_c350, 0x535c_3858, 0x4a8d_f156, 0x3845_e72b, 0x55bc_168d, 0x01f8_3d44, 0x9187_134f, 0x9c73_231c,
    0xc16b_785b, 0x0a47_80c5, 0x2fed_94f6, 0xa7a7_2c36, 0x876b_0142,
];

const LUCIA_KEY: u64 = 0x6b13_b6b4_3f95_9856;
const JASON_KEY: u64 = 0xfbf1_dae4_1545_b75d;

/// Lucia's own body parts (bodypart components of her wardrobe that cs_vicki's has not).
#[rustfmt::skip]
const LUCIA_BODY: [u32; 28] = [
    0x0156_dbab, 0x06be_d6f8, 0x07d2_7af3, 0x144e_6ee3, 0x1c2a_333b, 0x1da9_07af, 0x202c_c73f, 0x343c_3d48,
    0x4086_335a, 0x492e_ee75, 0x4940_0ca6, 0x5ba5_864b, 0x5ca5_6403, 0x5f68_91a8, 0x6675_a3a8, 0x998d_7603,
    0x9b09_8d4e, 0xa4ee_28a8, 0xabc6_37da, 0xb669_3d58, 0xc4a5_0ff5, 0xc692_bc3f, 0xcd0b_9b15, 0xdc18_0dce,
    0xdd50_0b66, 0xdde9_3772, 0xf058_5a87, 0xf4bb_0664,
];

static BASE: AtomicUsize = AtomicUsize::new(0);
static WEARS_SAID: AtomicU64 = AtomicU64::new(0);
/// `(ped, asked_look_12, r8, r9, replacement_look_8), last_time, consecutive_count`
static WEARS_LAST: Mutex<Option<((u64, [u8; 12], u8, u32, u64), std::time::Instant, u32)>> = Mutex::new(None);
static WEARS_SKIPPED: AtomicU64 = AtomicU64::new(0);
const WEARS_RUN: std::time::Duration = std::time::Duration::from_millis(1000);
/// Window for catching the game's ~0.85s–1.4s script re-dress ping-pong loop on replaced composed outfits.
const COMPOSED_LOOP_WINDOW: std::time::Duration = std::time::Duration::from_millis(3000);
/// A look's pieces: {component, wardrobe} pairs.
type Pieces = Vec<(u32, u32)>;
/// The pieces of the looks read this session, by look id and filed hash. Emptied when a
/// session starts.
static PIECES_SEEN: Mutex<Vec<((u32, u32), Option<Pieces>)>> = Mutex::new(Vec::new());
/// The game's outfits the guard has replaced this session (id, filed), each said once.
static GUARDED: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());
/// Set while our own code runs on the game's thread in the every-frame hook.
static IN_TICK: AtomicBool = AtomicBool::new(false);
static TICKS: AtomicU64 = AtomicU64::new(0);

/// How it stands with the character a lead is to wear, for the menu.
pub const NOT_YET: usize = 0;
pub const READY: usize = 1;
pub const NO_LOOKS: usize = 2;
pub const NOT_FOUND: usize = 3;

/// A world NPC ped tracked for `swap_places` (so we can both swap an already-spawned NPC into the
/// lead's look and cleanly restore the previous NPC back to its own original look when switching A -> B).
#[derive(Clone, Copy)]
struct TrackedPed {
    ped: u64,
    vtable: u64,
    gen_val: u32,
    record: usize,
    number: u32,
    orig_look: [u8; 16],
}

/// Story NPC peds seen passing through `outfit_entered` in their own genuine look this session.
static WORLD_NPCS: Mutex<Vec<TrackedPed>> = Mutex::new(Vec::new());

/// One of the two leads, and what is known of the character they wear.
pub struct Lead {
    index: usize,
    name: &'static str,
    key: u64,
    /// The lead's own model: its record and number, and its own default look (16 bytes of
    /// ours); 0 until the game's model map has it.
    record: AtomicUsize,
    number: AtomicUsize,
    own_look: AtomicUsize,
    /// The 16 bytes of ours that hold the other character's look, handed to the game.
    look: AtomicUsize,
    /// The character those bytes are of (its model key; 0: none taken yet), the hash its looks
    /// are filed under, how many looks it has, and how it stands ([`READY`], ...).
    other: AtomicU64,
    /// That character's own model (number and record), for "swap places": peds of it are
    /// dressed as the lead. `NO_MODEL` and 0 while no character is taken.
    other_number: AtomicUsize,
    other_record: AtomicUsize,
    /// Cleared when a session starts: the lead's own look's files are then asked for again
    /// for the character's model.
    stand_in_asked: AtomicBool,
    /// Cleared when a session starts: "body: theirs" then asks for the look's files again.
    body_asked: AtomicBool,
    filed: AtomicUsize,
    looks: AtomicUsize,
    status: AtomicUsize,
    busy: AtomicBool,
    /// Cleared when a session starts: the look's files are then asked for again.
    loaded: AtomicBool,
    /// The pieces of the look the lead wears now (the other character's body and clothes), for
    /// the guard against outfits with no body. Empty: not known.
    wearing_pieces: Mutex<Pieces>,
    /// The base skin (see [`BASE_SKIN_OFF`]): the composer's state the look lives in (0: none
    /// yet), the 16 bytes of ours that hold the character's last look (its files are the base
    /// skin's), whether the base skin is what the lead wears now, whether it has been made in
    /// this session, whether the state is of a session before, and whether the player is still
    /// to be dressed in it.
    skin_state: AtomicUsize,
    skin_files: AtomicUsize,
    skin_worn: AtomicBool,
    skin_made: AtomicBool,
    skin_stale: AtomicBool,
    skin_retry: AtomicUsize,
    /// Timestamp of the last character switch, used to ignore stale outfits from the previous character.
    swapped_at: Mutex<Option<std::time::Instant>>,
    /// What the every-frame hook last acted on: the character's key, the look, whether off.
    seen: Mutex<Option<(u64, usize, bool)>>,
    /// Last non-preview committed character key (`0` = own lead), so confirming a `Tab`/`LB`
    /// preview still triggers Instant Wardrobe & Wardrobe Profiles cleanly.
    committed: Mutex<Option<u64>>,
    /// "Lucia's clothes" (Mandy Love): an outfit of Lucia's own (her body in it) put on the
    /// worn character as the character's body with that outfit's clothes. The composer's state
    /// the made look lives in (0: none yet), the 16 bytes of ours that hold it, the outfit it
    /// was made from (id, filed), whether the state is of a session before, a guard against
    /// two at once, and the outfits already said in the log.
    merge_states: Mutex<Vec<u32>>,
    /// Every Lucia's-clothes look made this session: (outfit id, filed, worn look) and the look.
    merge_made: Mutex<Vec<((u32, u32, u64), usize)>>,
    /// The Lucia's-clothes look the lead was last dressed in: given to the copies the game builds
    /// of her (cutscenes), which it builds from her first outfit of the session (seen 2026-12-08:
    /// her black top in the prison cutscene, where she wears the orange jumpsuit).
    merge_current: AtomicUsize,
    /// Set while the session's first ped is built: no Lucia's-clothes look then. Built in one, the
    /// game took another path in the prison (seen 2026-12-08: her tank top after the mugshot, not
    /// the orange jumpsuit she keeps when built in the character's own look).
    merge_hold: AtomicBool,
    /// A Lucia's-clothes look put on again a moment later, its files loaded by then (seen
    /// 2026-12-08: the diner's grey hoodie, eaba8bc0:a03cdd16, showed as the prison's orange top,
    /// eaba8bc0:9ed83011, which the look made in its place no longer held): look, when, times left,
    /// and the ped dressed with the first word of it (its vtable), to know it is still that ped.
    /// Not only the player's ped: when Jason is played, Lucia is a ped of the game's beside him
    /// (2026-12-18: out of prison she kept the orange jumpsuit, and at the bar her new dress
    /// never showed, the redo having said "the player is not Lucia now" every time).
    merge_redo: Mutex<Option<(usize, std::time::Instant, u8, u64, u64)>>,
    /// "Naked" switched on with its key, and the look made for it this session.
    naked: AtomicBool,
    naked_look: AtomicUsize,
    /// Frames left to ask the game again for the naked look it refused (its files not loaded yet).
    naked_retry: AtomicUsize,
    /// The character's body, head and hair the last Lucia's-clothes look was put together on.
    merge_base: Mutex<Pieces>,
    merge_stale: AtomicBool,
    /// What the player chose for her at a mirror or in a shop (hair, make-up, nails ...), as the
    /// last outfit put together on her body had it: a story outfit on Lucia's body gets it too.
    chosen: Mutex<Pieces>,
    merge_busy: AtomicBool,
    merge_said: Mutex<Vec<(u32, u32)>>,
    /// World NPC peds currently disguised as this lead by `swap_places`, so switching A -> B (or
    /// turning `swap_places` / mod off) immediately restores A back to A's own original look.
    swapped_peds: Mutex<Vec<TrackedPed>>,
    /// The original look of an NPC ped just intercepted in `build_entered` (`ped == 0`), matched
    /// milliseconds later in `outfit_entered` once the live `ped` pointer is known.
    pending_built_orig: Mutex<Option<(usize, u32, [u8; 16], std::time::Instant)>>,
    /// Deferred restore retries for NPCs whose original outfit files needed a moment to load.
    restore_retry: Mutex<Vec<(TrackedPed, std::time::Instant, u8)>>,
    /// Previous tick's `settings::swap_places()` value, to react live to toggling the option.
    swap_places_seen: AtomicBool,
    /// Previous tick's `settings::wardrobe(index) != Off`, to clear stale locks when turned back on.
    wardrobe_on_seen: AtomicBool,
    /// Live world peds of this lead's own model seen in `outfit_entered` (verified via ped pool gen),
    /// so swapping the non-controlled companion lead (e.g. Lucia while playing Jason) applies immediately.
    live_peds: Mutex<Vec<(u64, u64, u32)>>,
    /// Deferred retry for `dress_player` when a newly-chosen character's outfit files finish streaming.
    dress_retry: Mutex<Option<(usize, u64, std::time::Instant, u8)>>,
}

impl Lead {
    const fn new(index: usize, name: &'static str, key: u64) -> Lead {
        Lead {
            index,
            name,
            key,
            record: AtomicUsize::new(0),
            number: AtomicUsize::new(NO_MODEL as usize),
            own_look: AtomicUsize::new(0),
            look: AtomicUsize::new(0),
            other: AtomicU64::new(0),
            other_number: AtomicUsize::new(NO_MODEL as usize),
            other_record: AtomicUsize::new(0),
            stand_in_asked: AtomicBool::new(false),
            body_asked: AtomicBool::new(false),
            filed: AtomicUsize::new(0),
            looks: AtomicUsize::new(0),
            status: AtomicUsize::new(NOT_YET),
            busy: AtomicBool::new(false),
            loaded: AtomicBool::new(true),
            wearing_pieces: Mutex::new(Vec::new()),
            skin_state: AtomicUsize::new(0),
            skin_files: AtomicUsize::new(0),
            skin_worn: AtomicBool::new(false),
            skin_made: AtomicBool::new(false),
            skin_stale: AtomicBool::new(false),
            skin_retry: AtomicUsize::new(0),
            swapped_at: Mutex::new(None),
            seen: Mutex::new(None),
            committed: Mutex::new(None),
            merge_states: Mutex::new(Vec::new()),
            merge_made: Mutex::new(Vec::new()),
            merge_current: AtomicUsize::new(0),
            merge_hold: AtomicBool::new(false),
            merge_redo: Mutex::new(None),
            naked: AtomicBool::new(false),
            naked_look: AtomicUsize::new(0),
            naked_retry: AtomicUsize::new(0),
            merge_base: Mutex::new(Vec::new()),
            merge_stale: AtomicBool::new(false),
            chosen: Mutex::new(Vec::new()),
            merge_busy: AtomicBool::new(false),
            merge_said: Mutex::new(Vec::new()),
            swapped_peds: Mutex::new(Vec::new()),
            pending_built_orig: Mutex::new(None),
            restore_retry: Mutex::new(Vec::new()),
            swap_places_seen: AtomicBool::new(true),
            wardrobe_on_seen: AtomicBool::new(true),
            live_peds: Mutex::new(Vec::new()),
            dress_retry: Mutex::new(None),
        }
    }
}

static LEADS: [Lead; settings::LEADS] = [Lead::new(0, "Lucia", LUCIA_KEY), Lead::new(1, "Jason", JASON_KEY)];

/// How many looks the mod adds to those of the character a lead is to wear: Vicki's / Mandy's base skin.
pub fn extra_looks(lead: usize) -> usize {
    usize::from(matches!(settings::character(lead).key, VICKI_KEY | MANDY_KEY))
}

/// Number of own looks discovered for the character `lead` is wearing (`0` if not loaded yet).
pub fn looks(lead: usize) -> usize {
    LEADS.get(lead).map_or(0, |l| l.looks.load(Relaxed))
}

/// Load status for the character `lead` is wearing (`NOT_YET`, `READY`, `NO_LOOKS`, `NOT_FOUND`).
pub fn status(lead: usize) -> usize {
    LEADS.get(lead).map_or(NOT_YET, |l| l.status.load(Relaxed))
}

/// Which lead (`0` Lucia, `1` Jason) the player is currently controlling, if known.
#[allow(dead_code)]
pub fn active_lead() -> Option<usize> {
    let player = local_player();
    if player < 0x1_0000 {
        return None;
    }
    let model = mem::u64(player as usize + 0x20)?;
    for lead in &LEADS {
        if !lead.known() {
            continue;
        }
        let own = lead.record.load(Relaxed) as u64;
        let alt = if lead.body_theirs() { lead.other_record.load(Relaxed) as u64 } else { 0 };
        if (own != 0 && model == own) || (alt != 0 && model == alt) {
            return Some(lead.index);
        }
    }
    None
}

fn at(rva: usize) -> usize {
    BASE.load(Relaxed) + rva
}

#[derive(Clone, Copy)]
struct Model {
    number: u32,
    record: usize,
}

fn record_of(number: u32) -> Option<usize> {
    if number == NO_MODEL {
        return None;
    }
    let in_use = mem::u64(at(IN_USE))? as usize;
    if mem::u8(in_use + (number >> 3) as usize)? >> (number & 7) & 1 == 0 {
        return None;
    }
    let records = mem::u64(at(RECORDS))? as usize;
    let stride = mem::u32(at(STRIDE))? as usize;
    if records == 0 {
        return None;
    }
    let record = mem::u64(records + number as usize * stride)? as usize;
    (record != 0).then_some(record)
}

/// The model of `key`, the way the game's own lookup goes through its map.
fn lookup(key: u64) -> Option<Model> {
    let buckets = u64::from(mem::u32(at(MAP_COUNT))?);
    if key == 0 || buckets == 0 {
        return None;
    }
    let bucket = at(MAP_BUCKETS) + (key % buckets) as usize * BUCKET;
    let entries = (mem::u32(bucket + 4)? as usize).min(1 << 20);
    let (keys, numbers) = (mem::u64(bucket + 8)? as usize, mem::u64(bucket + 0x18)? as usize);
    let i = (0..entries).find(|&i| mem::u64(keys + i * 8) == Some(key))?;
    let number = mem::u32(numbers + i * 4)? & NO_MODEL;
    Some(Model { number, record: record_of(number)? })
}

fn local_player() -> u64 {
    mem::u64(at(LOCAL_PLAYER)).unwrap_or(0)
}

/// If `ped` is currently a live `CPed` in the game's ped pool, returns its pool generation value.
/// Safe against freed/reused slots and non-pool dummy peds.
fn ped_pool_gen(ped: u64) -> Option<u32> {
    let ped = ped as usize;
    if ped < 0x1_0000 {
        return None;
    }
    let pool = mem::u64(at(PED_POOL))? as usize;
    if pool < 0x1_0000 {
        return None;
    }
    let items = mem::u64(pool)? as usize;
    let stride = mem::u32(pool + 8)? as usize;
    let count = mem::u32(pool + 0x0C)? as usize;
    let gen_ptr = mem::u64(pool + 0x28)? as usize;
    let mask = mem::u32(pool + 0x30)?;
    if items < 0x1_0000 || gen_ptr < 0x1_0000 || stride == 0 || ped < items {
        return None;
    }
    let off = ped - items;
    if off % stride != 0 {
        return None;
    }
    let idx = off / stride;
    if idx >= count {
        return None;
    }
    let g = mem::u32(gen_ptr + idx * 4)?;
    if (mask & !g) == 0 && mem::u8(ped + ENT_KIND_OFF) == Some(3) {
        Some(g)
    } else {
        None
    }
}

fn ped_still_matches(tp: &TrackedPed) -> bool {
    tp.ped >= 0x1_0000
        && tp.vtable >= 0x1_0000
        && tp.ped != local_player()
        && ped_pool_gen(tp.ped) == Some(tp.gen_val)
        && mem::u64(tp.ped as usize) == Some(tp.vtable)
        && mem::u64(tp.ped as usize + 0x20) == Some(tp.record as u64)
}

fn has_outfit_record(look: &[u8; 16]) -> bool {
    let record_of: OutfitRecordOf = unsafe { std::mem::transmute(at(OUTFIT_RECORD_OF)) };
    let rec = unsafe { record_of(look.as_ptr()) } as usize;
    rec >= 0x1_0000 && mem::u64(rec + 0x3d8).is_some()
}

fn read_look12(appearance: u64) -> Option<[u8; 16]> {
    let mut out = [0u8; 16];
    if mem::bytes(appearance as usize, &mut out[..12]) && out[..8] != [0u8; 8] {
        Some(out)
    } else {
        None
    }
}

/// Records a story NPC seen in its own genuine default look (`kind == 4`, `filed == model wardrobe`)
/// so live `swap_places` can both swap it into a lead and restore it later without scanning pools.
fn note_world_npc(ped: u64, record: usize, appearance: u64) {
    if ped < 0x1_0000 || record < 0x1_0000 || appearance < 0x1_0000 || ped == local_player() {
        return;
    }
    if !mem::u8(appearance as usize + 8).is_some_and(|k| k & 0xf == 4) {
        return;
    }
    let Some(wardrobe) = mem::u32(record + RECORD_WARDROBE).filter(|&w| w != 0) else { return };
    if mem::u32(appearance as usize + 4) != Some(wardrobe) {
        return;
    }
    let Some(key64) = mem::u64(record + MI_KEY64_OFF).filter(|&k| k != 0) else { return };
    if !crate::roster::ALL.iter().any(|c| c.2 == key64) {
        return;
    }
    let Some(gen_val) = ped_pool_gen(ped) else { return };
    let Some(vtable) = mem::u64(ped as usize).filter(|&v| v >= 0x1_0000) else { return };
    let Some(orig_look) = read_look12(appearance) else { return };
    let number = lookup(key64).map_or(NO_MODEL, |m| m.number);
    let tp = TrackedPed { ped, vtable, gen_val, record, number, orig_look };
    if let Ok(mut list) = WORLD_NPCS.lock() {
        if let Some(slot) = list.iter_mut().find(|x| x.ped == ped) {
            *slot = tp;
        } else {
            if list.len() >= 64 {
                list.retain(ped_still_matches);
                if list.len() >= 64 {
                    list.remove(0);
                }
            }
            list.push(tp);
        }
    }
}

type DefaultLook = unsafe extern "C" fn(*mut u8, u32, u32);
type LoadLook = unsafe extern "C" fn(*mut u8, u32, *const u8, u8);
type OutfitRecordOf = unsafe extern "C" fn(*const u8) -> u64;
type Dress = unsafe extern "C" fn(u64, *const u8, u8, u64, *const u8, *const u8) -> u8;

/// The game's routines this calls, on its own threads, with the arguments its own code gives them.
fn default_look() -> DefaultLook {
    unsafe { std::mem::transmute(at(DEFAULT_LOOK)) }
}
fn load_look() -> LoadLook {
    unsafe { std::mem::transmute(at(LOAD_LOOK)) }
}

/// A model's look of that number, as the game's routine fills it (12 bytes of the 16), and the
/// hash it is filed under.
fn look_of(number: u32, index: usize) -> ([u8; 16], u32) {
    let mut look = [0u8; 16];
    // SAFETY: the game's routine that fills a model's default appearance, 16 bytes of ours.
    unsafe { default_look()(look.as_mut_ptr(), number, index as u32) };
    (look, u32::from_le_bytes([look[4], look[5], look[6], look[7]]))
}

/// Lucia's own head-side pieces (head, hair base, eyes, teeth) and the ones that mark her as Lucia,
/// from the Modmee Character Editor (g_lucia_face, g_lucia_ident; GPL-3.0): never put on the character.
const LUCIA_FACE: [u32; 13] = [
    0x9b09_8d4e, 0x144e_6ee3, 0x2e50_b2e8, 0x5305_781b, 0x776b_20b8, 0xadb2_06b7, 0x9a20_772d, 0x72c8_3830, 0x07d2_7af3, 0x492e_ee75,
    0x1058_a252, 0x02b8_4ee7, 0xafa8_b4c2,
];

/// The hair, make-up, nails ... of an outfit that are not the worn look's own nor Lucia's face.
fn chosen_of(pieces: &[(u32, u32)], base: &[(u32, u32)]) -> Pieces {
    pieces
        .iter()
        .filter(|p| !zrox::is_wearable(p.0) && look_items::is_chosen_look(p.0) && !LUCIA_BODY.contains(&p.0) && !LUCIA_FACE.contains(&p.0) && !LUCIA_PARTS.contains(&p.0))
        .filter(|p| !base.iter().any(|b| b.0 == p.0))
        .copied()
        .collect()
}

/// Has the game load a look's files for a model, as its make-the-player routine does.
fn ask_files(number: u32, look: usize) {
    let out: &'static mut [u8; 0x40] = Box::leak(Box::new([0u8; 0x40]));
    // SAFETY: the game's loader with the arguments its make-the-player routine gives it.
    unsafe { load_look()(out.as_mut_ptr(), number, look as *const u8, 1) };
}

impl Lead {
    /// The lead's own model, once the game's model map has it: its record, its number, and
    /// its own default look.
    fn known(&self) -> bool {
        if self.record.load(Relaxed) != 0 {
            return true;
        }
        let Some(own) = lookup(self.key) else {
            return false;
        };
        if self.busy.swap(true, Relaxed) {
            return false;
        }
        if self.record.load(Relaxed) == 0 {
            let look: &'static mut [u8; 16] = Box::leak(Box::new(look_of(own.number, 0).0));
            self.own_look.store(look.as_ptr() as usize, Relaxed);
            self.number.store(own.number as usize, Relaxed);
            self.record.store(own.record, Relaxed);
        }
        self.busy.store(false, Relaxed);
        true
    }

    /// Whether the lead is to wear another character now, and that character's look is taken.
    fn wearing(&self) -> bool {
        let key = settings::character(self.index).key;
        if key == 0 || settings::restore() || !self.known() {
            return false;
        }
        if self.other.load(Relaxed) == key {
            return self.status.load(Relaxed) == READY;
        }
        if self.busy.swap(true, Relaxed) {
            return false;
        }
        let taken = self.take(key);
        self.busy.store(false, Relaxed);
        taken
    }

    /// Takes the character of `key`: counts its looks, takes the one asked for into our 16
    /// bytes, and has the game load that look's files for the lead's model.
    fn take(&self, key: u64) -> bool {
        let who = settings::character(self.index).name;
        self.other_number.store(NO_MODEL as usize, Relaxed);
        self.other_record.store(0, Relaxed);
        let Some(other) = lookup(key) else {
            self.looks.store(0, Relaxed);
            self.status.store(NOT_FOUND, Relaxed);
            self.other.store(key, Relaxed);
            say(format_args!("{} wears: {who} (key {key:#018x}) is not among the game's models: left as the game has them", self.name));
            return false;
        };
        let filed = mem::u32(other.record + RECORD_WARDROBE).unwrap_or(0);
        // The character's looks: numbers from 0 for as long as the look is filed under the
        // character's own hash and is not the first one again.
        let mut count = 0;
        let mut first = 0u32;
        while filed != 0 && count < MOST_LOOKS {
            let (look, under) = look_of(other.number, count);
            let id = u32::from_le_bytes([look[0], look[1], look[2], look[3]]);
            if under != filed || (count > 0 && id == first) {
                break;
            }
            if count == 0 {
                first = id;
            }
            count += 1;
        }
        if count == 0 {
            self.looks.store(0, Relaxed);
            self.status.store(NO_LOOKS, Relaxed);
            self.other.store(key, Relaxed);
            say(format_args!(
                "{} wears: {who} (model {}) has no looks of its own (filed under {filed:#010x}): cannot be worn, left as the game has them",
                self.name, other.number
            ));
            return false;
        }
        // The look asked for: one of the character's own, or the one the mod adds after them
        // (Vicki's base skin); if that cannot be made, her last look.
        let asked = settings::look(self.index).min(count - 1 + extra_looks(self.index));
        let skin = if asked == count { self.base_skin(other.number, count, filed) } else { None };
        let index = if skin.is_some() { count } else if asked == count { self.skin_from(count) } else { asked.min(count - 1) };
        let new = skin.unwrap_or_else(|| look_of(other.number, index).0);
        let look = match self.look.load(Relaxed) {
            0 => {
                let fresh: &'static mut [u8; 16] = Box::leak(Box::new([0u8; 16]));
                self.look.store(fresh.as_ptr() as usize, Relaxed);
                fresh.as_ptr() as usize
            }
            there => there,
        };
        // SAFETY: the 16 bytes of ours for this lead's look, written on the game's own thread.
        unsafe { std::ptr::copy_nonoverlapping(new.as_ptr(), look as *mut u8, 12) };
        self.skin_worn.store(skin.is_some(), Relaxed);
        if skin.is_none() {
            ask_files(self.number.load(Relaxed) as u32, look);
            self.note_pieces(look, who);
        }
        self.filed.store(filed as usize, Relaxed);
        self.looks.store(count, Relaxed);
        // `loaded` is left as it is: the files are asked for again when the lead's ped is
        // built this session, as the built-in mod and alpha 4.0 did.
        self.other_number.store(other.number as usize, Relaxed);
        self.other_record.store(other.record, Relaxed);
        self.stand_in_asked.store(false, Relaxed);
        self.status.store(READY, Relaxed);
        self.other.store(key, Relaxed);
        say(format_args!(
            "{} wears: peds of {}'s model {} (record {:#x}) are dressed as {who} in {:02x?} (model {}, look {index} of {count}); its files were asked for",
            self.name,
            self.name,
            self.number.load(Relaxed),
            self.record.load(Relaxed),
            &new[..12],
            other.number
        ));
        true
    }

    /// Clears cached merged/naked/chosen looks when switching character or restoring the original lead.
    fn clear_merged(&self) {
        self.merge_current.store(0, Relaxed);
        self.naked.store(false, Relaxed);
        self.naked_look.store(0, Relaxed);
        self.naked_retry.store(0, Relaxed);
        if let Ok(mut r) = self.merge_redo.lock() {
            *r = None;
        }
        if let Ok(mut b) = self.merge_base.lock() {
            b.clear();
        }
        // Clear chosen hair/makeup from the previous character so it never leaks onto the next character.
        if let Ok(mut c) = self.chosen.lock() {
            c.clear();
        }
    }

    fn note_swapped(&self) {
        if let Ok(mut t) = self.swapped_at.lock() {
            *t = Some(std::time::Instant::now());
        }
    }

    fn recently_swapped(&self) -> bool {
        self.swapped_at
            .lock()
            .ok()
            .and_then(|t| *t)
            .is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(4))
    }

    /// Records a real live world ped of this lead's own model (verified in `RVA_PED_POOL`).
    fn remember_live_ped(&self, ped: u64) {
        if ped < 0x1_0000 {
            return;
        }
        let own_rec = self.record.load(Relaxed) as u64;
        if own_rec == 0 || mem::u64(ped as usize + 0x20) != Some(own_rec) {
            return;
        }
        let Some(gen_val) = ped_pool_gen(ped) else { return };
        let Some(vtable) = mem::u64(ped as usize).filter(|&v| v >= 0x1_0000) else { return };
        if let Ok(mut list) = self.live_peds.lock() {
            if let Some(slot) = list.iter_mut().find(|x| x.0 == ped) {
                *slot = (ped, vtable, gen_val);
            } else {
                list.retain(|&(p, vt, g)| {
                    ped_pool_gen(p) == Some(g)
                        && mem::u64(p as usize) == Some(vt)
                        && mem::u64(p as usize + 0x20) == Some(own_rec)
                });
                if list.len() >= 8 {
                    list.remove(0);
                }
                list.push((ped, vtable, gen_val));
            }
        }
    }

    /// Asks the game to dress the controlled player (and any live companion ped of this lead's
    /// own model seen in this session, verified via ped pool generation) in `look` at once.
    fn dress_player(&self, look: usize, what: &str) -> bool {
        let player = local_player();
        let own_rec = self.record.load(Relaxed) as u64;
        let model = mem::u64(player as usize + 0x20);
        let theirs = self.body_theirs() && model == Some(self.other_record.load(Relaxed) as u64);
        let player_is_lead = player >= 0x1_0000 && (model == Some(own_rec) || theirs);

        let mut any_target = false;
        let mut all_ok = true;

        if player_is_lead {
            any_target = true;
            if !self.dress_at(player, look, what) {
                all_ok = false;
            }
        }

        // Also dress live companion ped(s) of this lead (e.g. Lucia standing next to Jason)
        // without scanning pools: only peds already observed in `outfit_entered` & verified live.
        let companions: Vec<u64> = {
            let Ok(mut list) = self.live_peds.lock() else {
                return if any_target { all_ok } else { true };
            };
            list.retain(|&(p, vt, g)| {
                p >= 0x1_0000
                    && ped_pool_gen(p) == Some(g)
                    && mem::u64(p as usize) == Some(vt)
                    && mem::u64(p as usize + 0x20) == Some(own_rec)
            });
            list.iter().map(|&(p, _, _)| p).filter(|&p| p != player).collect()
        };
        for comp in companions {
            any_target = true;
            if !self.dress_at(comp, look, &format!("{what} (companion)")) {
                all_ok = false;
            }
        }

        if !any_target {
            say(format_args!("  the player is not {} now: it shows when the game next dresses them", self.name));
            return true;
        }
        all_ok
    }

    /// Asks the game to dress `ped` in `look` again: the player's ped, or a ped of the game's of
    /// this lead's model (Lucia beside Jason) if it is still the ped it was, by its first word
    /// (`vtable`) and its model. Else nothing is done.
    fn dress_again(&self, ped: u64, vtable: u64, look: usize, what: &str) -> bool {
        let player = local_player();
        if ped == 0 || ped == player {
            return self.dress_player(look, what);
        }
        let record = self.record.load(Relaxed) as u64;
        if ped < 0x1_0000 || vtable < 0x1_0000 || mem::u64(ped as usize) != Some(vtable) || mem::u64(ped as usize + 0x20) != Some(record) {
            say(format_args!("  the ped at {ped:#x} is no longer {}: {what} is left to the game", self.name));
            return false;
        }
        self.dress_at(ped, look, &format!("{what} (not the player: a ped of the game's)"))
    }

    /// The game's dress routine for `ped`, as its own wrapper calls it.
    fn dress_at(&self, player: u64, look: usize, what: &str) -> bool {
        // SAFETY: two of the game's routines with the arguments its own code gives them.
        let (record_of, dress): (OutfitRecordOf, Dress) = unsafe { (std::mem::transmute(at(OUTFIT_RECORD_OF)), std::mem::transmute(at(DRESS))) };
        // SAFETY: as above, on the game's own thread.
        let record = unsafe { record_of(look as *const u8) } as usize;
        let Some(token) = mem::u64(record + 0x3d8).filter(|_| record >= 0x1_0000) else {
            say(format_args!("  the outfit record of {what} was not found: it shows when the game next dresses them"));
            return false;
        };
        let blocks = [[0u8; 32]; 2];
        // SAFETY: as above; the blocks are ours and empty.
        let done = unsafe { dress(player, look as *const u8, 2, token, blocks[0].as_ptr(), blocks[1].as_ptr()) };
        say(format_args!("  the game was asked to dress the ped at {player:#x} in {what}: {}", if done != 0 { "taken" } else { "refused" }));
        done != 0
    }

    /// After a change of the character or of the look, or the mod turned on: the look asked
    /// for is taken into the same 16 bytes, its files asked for, and the player dressed in it.
    fn put_on(&self) -> bool {
        if !self.wearing() {
            return false;
        }
        let Some(other) = lookup(self.other.load(Relaxed)) else {
            return false;
        };
        let count = self.looks.load(Relaxed).max(1);
        let asked = settings::look(self.index).min(count - 1 + extra_looks(self.index));
        let skin = if asked == count { self.base_skin(other.number, count, self.filed.load(Relaxed) as u32) } else { None };
        let index = if skin.is_some() { count } else if asked == count { self.skin_from(count) } else { asked.min(count - 1) };
        let new = match skin {
            Some(made) => made,
            None => {
                let (new, under) = look_of(other.number, index);
                if under as usize != self.filed.load(Relaxed) {
                    say(format_args!("{} wears: {} has no look {index}: the look stays as it is", self.name, settings::character(self.index).name));
                    return false;
                }
                new
            }
        };
        self.clear_merged();
        self.note_swapped();
        clear_kept_state(self.index);
        if let Ok(mut last) = WEARS_LAST.lock() {
            *last = None;
        }
        if let Ok(mut r) = self.dress_retry.lock() {
            *r = None;
        }
        let look = self.look.load(Relaxed);
        // SAFETY: the 16 bytes of ours for this lead's look, written on the game's own thread.
        unsafe { std::ptr::copy_nonoverlapping(new.as_ptr(), look as *mut u8, 12) };
        self.skin_worn.store(skin.is_some(), Relaxed);
        if skin.is_none() {
            ask_files(self.number.load(Relaxed) as u32, look);
            self.note_pieces(look, settings::character(self.index).name);
        }
        say(format_args!(
            "{} wears: the look is now {:02x?} ({}, look {index}{})",
            self.name,
            &new[..12],
            settings::character(self.index).name,
            if skin.is_some() { ", the base skin" } else { "" }
        ));
        // A look just made is at times not taken in the same frame: asked again for a while.
        let dressed = self.dress_player(look, if skin.is_some() { "the base skin" } else { "the other look" });
        self.skin_retry.store(if skin.is_some() && !dressed { 60 } else { 0 }, Relaxed);
        if !skin.is_some() && !dressed {
            if let Some(tag) = mem::u64(look) {
                if let Ok(mut r) = self.dress_retry.lock() {
                    *r = Some((look, tag, std::time::Instant::now() + std::time::Duration::from_millis(500), 2));
                }
            }
        }
        dressed
    }

    /// The look whose files the worn look needs: itself, or for the base skin the character's
    /// last look (the base skin is that look with pieces left out).
    fn files_look(&self) -> usize {
        if self.skin_worn.load(Relaxed) { self.skin_files.load(Relaxed) } else { self.look.load(Relaxed) }
    }

    /// The look the base skin is made of: Mandy's first, Vicki's last.
    fn skin_from(&self, count: usize) -> usize {
        if settings::character(self.index).key == MANDY_KEY { 0 } else { count - 1 }
    }

    /// Vicki's base skin (see [`BASE_SKIN_OFF`]): her last look's pieces without the five, put
    /// together by the game's composer in a state of ours, which the look lives in until it is
    /// made again. `None`: it could not be made now.
    fn base_skin(&self, number: u32, count: usize, filed: u32) -> Option<[u8; 16]> {
        let who = settings::character(self.index).name;
        let from = self.skin_from(count);
        let off: &[u32] = if settings::character(self.index).key == MANDY_KEY { &MANDY_SKIN_OFF } else { &BASE_SKIN_OFF };
        let (last, _) = look_of(number, from);
        let files = match self.skin_files.load(Relaxed) {
            0 => {
                let fresh: &'static mut [u8; 16] = Box::leak(Box::new([0u8; 16]));
                self.skin_files.store(fresh.as_ptr() as usize, Relaxed);
                fresh.as_ptr() as usize
            }
            there => there,
        };
        // SAFETY: 16 bytes of ours, written on the game's own thread.
        unsafe { std::ptr::copy_nonoverlapping(last.as_ptr(), files as *mut u8, 12) };
        ask_files(self.number.load(Relaxed) as u32, files);
        let Some(whole) = look_pieces(files as u64).filter(|p| !p.is_empty()) else {
            say(format_args!("{} wears: {who}'s base skin: the pieces of look {} could not be read: not made", self.name, from));
            return None;
        };
        let pieces: Pieces = whole.iter().filter(|p| !off.contains(&p.0)).copied().collect();
        let c = composer();
        let mut out = Sixteen([0; 16]);
        let (place, blocks) = (Sixteen([0; 16]), [[0u8; 32]; 2]);
        let stale = self.skin_stale.swap(false, Relaxed);
        let mut made = false;
        // SAFETY: on the game's own thread, under the game's lock for its composer, with a state
        // that is ours; the routines get the arguments the game's own composer gives them (as
        // the test builds 0.5.3 to 0.5.6 did).
        unsafe {
            (c.lock)(c.the_lock);
            let mut state = self.skin_state.load(Relaxed) as u32;
            if state != 0 && stale {
                // The state of the session before is given back first.
                (c.clear)(state);
                (c.release)(state);
                state = 0;
            }
            if state == 0 {
                let (mut fresh, mut reused) = (0u32, 0u8);
                (c.alloc)(&mut fresh, &mut reused, 1);
                if fresh != 0 && fresh != u32::MAX {
                    state = fresh;
                }
                self.skin_state.store(state as usize, Relaxed);
            }
            if state != 0 {
                (c.clear)(state);
                for piece in &pieces {
                    let pair = [piece.0, piece.1];
                    (c.add)(pair.as_ptr(), state, 0, 0);
                }
                let entry = (c.entry_of)(state) as usize;
                if entry >= 0x1_0000 && mem::u32(entry + 4).is_some() {
                    if mem::u32(entry + 4) == Some(0) {
                        ((entry + 4) as *mut u32).write_unaligned(filed ^ 0x5a5a_0015);
                    }
                    (c.recompute)(entry as u64);
                    (c.make)(out.0.as_mut_ptr(), entry as u64, 1, place.0.as_ptr(), blocks[0].as_ptr(), blocks[1].as_ptr());
                    made = out.0[..8] != [0u8; 8];
                }
            }
            (c.unlock)(c.the_lock);
        }
        say(format_args!(
            "{} wears: {who}'s base skin: look {} has {} pieces, {} left out, {} put together: {}",
            self.name,
            from,
            whole.len(),
            whole.len() - pieces.len(),
            pieces.len(),
            if made { format!("the look made is {:02x?}", &out.0[..12]) } else { "no look came of it".to_string() }
        ));
        if !made {
            return None;
        }
        if let Ok(mut held) = self.wearing_pieces.lock() {
            *held = pieces;
        }
        self.skin_made.store(true, Relaxed);
        Some(out.0)
    }

    /// In a new session the base skin's look is gone with the session before: made again at
    /// the first request to dress or build a ped, into the same 16 bytes.
    fn skin_again(&self) {
        if !self.skin_worn.load(Relaxed) || self.skin_made.load(Relaxed) {
            return;
        }
        let key = settings::character(self.index).key;
        if key == 0 || settings::restore() || self.other.load(Relaxed) != key || self.status.load(Relaxed) != READY {
            return;
        }
        let (Some(other), look) = (lookup(key), self.look.load(Relaxed)) else {
            return;
        };
        // Tried once a session: if it cannot be made, the look of the session before stays in
        // the 16 bytes and the guard decides.
        self.skin_made.store(true, Relaxed);
        if let Some(made) = self.base_skin(other.number, self.looks.load(Relaxed).max(1), self.filed.load(Relaxed) as u32) {
            // SAFETY: the 16 bytes of ours for this lead's look, written on the game's own thread.
            unsafe { std::ptr::copy_nonoverlapping(made.as_ptr(), look as *mut u8, 12) };
        }
    }

    /// The lead as the game has them again, at once: dressed in their own default look.
    fn take_off(&self) {
        self.clear_merged();
        self.note_swapped();
        if let Ok(mut last) = WEARS_LAST.lock() {
            *last = None;
        }
        if let Ok(mut r) = self.dress_retry.lock() {
            *r = None;
        }
        let own = self.own_look.load(Relaxed);
        if !self.known() || own == 0 {
            self.restore_swapped_peds(0);
            return;
        }
        ask_files(self.number.load(Relaxed) as u32, own);
        if !self.dress_player(own, "their own default look") {
            if let Some(tag) = mem::u64(own) {
                if let Ok(mut r) = self.dress_retry.lock() {
                    *r = Some((own, tag, std::time::Instant::now() + std::time::Duration::from_millis(500), 2));
                }
            }
        }
        self.restore_swapped_peds(0);
    }

    /// Has the game load the look's files for the lead's model if this session has not yet.
    fn files_this_session(&self, look: u64) {
        if self.loaded.swap(true, Relaxed) || look == 0 {
            return;
        }
        let files = if look as usize == self.look.load(Relaxed) { self.files_look() } else { look as usize };
        ask_files(self.number.load(Relaxed) as u32, files);
        say(format_args!("{} wears: a new session: the look's files were asked for again", self.name));
    }

    /// The look to put on in place of `appearance`, if any.
    fn worn(&self, appearance: u64) -> Option<u64> {
        if appearance < 0x1_0000 {
            return None;
        }
        let filed = mem::u32(appearance as usize + 4)?;
        let composed = mem::u8(appearance as usize + 8).is_some_and(|k| k & 0xf == 3);
        if !self.wearing() {
            // The way back. Lucia's: a composed outfit that holds none of her own body (made
            // while she wore another character) is replaced by her own default look.
            //
            // Only once the lead has played as someone else (`settings::swapped`). Until then
            // nothing is read and nothing replaced: the game also makes outfits of Lucia's own
            // with only her head in them (20 of the 39 pieces of the whole one in the report of
            // 2026-12-06), and those hold none of the body parts either. And never one whose
            // pieces are all part of an outfit of hers seen this session with her body in it.
            //
            // Jason's (since alpha 1.4): he had none, and a save made while he played as Raul,
            // loaded with Jason as himself, showed him invisible (2026-12-06: the outfit on
            // record no longer fits him). There is no list of his body parts, so the outfit is
            // weighed against his own default look.
            let own = self.own_look.load(Relaxed) as u64;
            if !composed || own == 0 || !settings::swapped(self.index) {
                return None;
            }
            let pieces = look_pieces(appearance)?;
            if self.index == 0 {
                if lucias_body(&pieces) || part_of_hers(&pieces) {
                    return None;
                }
                return Some(own);
            }
            // Seen 2026-12-06 on the save itself: the outfit the game puts together for Jason
            // as himself after he played as Raul holds 13 pieces, 7 of the 37 of his own default
            // look: his hair and clothes with no body under them. The same guard as for a worn
            // look: under two thirds of his own look's pieces, and his own default look is put
            // on in its place.
            let whole = look_pieces(own)?;
            let held = whole.iter().filter(|p| pieces.contains(p)).count();
            let bodiless = !whole.is_empty() && held * 3 < whole.len() * 2;
            let id = mem::u32(appearance as usize).unwrap_or(0);
            if let Ok(mut said) = GUARDED.lock() {
                if !said.contains(&(id, filed)) && said.len() < 4096 {
                    said.push((id, filed));
                    say(format_args!(
                        "{} wears: the game's outfit id {id:#010x} filed {filed:#010x} ({} pieces) holds {held} of his own default look's {}: {}",
                        self.name,
                        pieces.len(),
                        whole.len(),
                        if bodiless { "no body in it, his own default look is put on in its place" } else { "left as it is" }
                    ));
                }
            }
            return bodiless.then_some(own);
        }
        // The worn look itself, asked for again (the game copies a ped's look to another ped,
        // and the base skin is a composed look of our own): never replaced.
        let ours = self.look.load(Relaxed);
        if ours != 0 && mem::u64(appearance as usize).is_some() && mem::u64(appearance as usize) == mem::u64(ours) {
            return None;
        }
        // The look made of Lucia's clothes on the character's body, asked for again: kept.
        let asked = mem::u64(appearance as usize);
        if asked.is_some() && self.merge_made.lock().is_ok_and(|m| m.iter().any(|l| mem::u64(l.1) == asked)) {
            return None;
        }
        // When Wardrobe is OFF, a composed outfit whose pieces match the worn look exactly
        // (assembled by `fit_states` / `piece_added`) is left alone so the game finishes cleanly.
        if composed && settings::wardrobe(self.index) == Wardrobe::Off {
            if let Some(pieces) = look_pieces(appearance) {
                let (held, of) = self.of_worn(&pieces);
                if of > 0 && held == of && pieces.len() == of {
                    return None;
                }
            }
        }
        // "Naked": every outfit the game asks for is the naked look, but for one piece it adds
        // on top (a bag, kind 1), which is left to it.
        if self.index == 0 && self.naked.load(Relaxed) && !mem::u8(appearance as usize + 8).is_some_and(|k| k & 0xf == 1) {
            let naked = self.naked_look.load(Relaxed);
            if naked != 0 && asked == mem::u64(naked) {
                return None;
            }
            if let Some(look) = self.naked_made() {
                return Some(look);
            }
        }
        if composed {
            let mode = settings::wardrobe(self.index);
            if mode != Wardrobe::Off {
                let pieces = look_pieces(appearance);
                // Lucia's own body in it: put together from nothing for Lucia herself.
                let hers = self.index == 0 && pieces.as_ref().is_some_and(|p| lucias_body(p));
                // The guard: an outfit of the game's that holds neither Lucia's own body nor
                // at least half of the pieces of the look the lead wears has no body to show
                // (seen 2026-12-05: 20 to 23 pieces, drawn as floating clothes). It is not let
                // through; the worn look is put on in its place.
                let (held, of) = pieces.as_ref().map_or((0, 0), |p| self.of_worn(p));
                // Two thirds since alpha 1.1 (0.6.2 had three quarters, 0.5.1 a half). Every
                // outfit seen without a body held 60% of the worn look's pieces or fewer (21 of
                // Vicki's 35, 15 of Raul's 26), every whole one 77% or more (27 of 35, with the
                // save's clothes in place of some of hers): two thirds leaves room both ways.
                // With the files asked for early (`ready_early`) the game should no longer
                // hand such an outfit over at a load at all; this stays for what is left.
                // An outfit the game put together on a Lucia's-clothes look (seen 2026-12-08: 25
                // of the worn look's 39, the prison clothes on Mandy's body) holds that body.
                let on_merged = pieces.as_ref().is_some_and(|p| {
                    self.merge_base.lock().is_ok_and(|b| !b.is_empty() && b.iter().filter(|x| p.contains(x)).count() * 3 >= b.len() * 2)
                });
                // The character's body is in it: what is others is her hair, make-up, nails or clothes,
                // and those the player chose. Left as it is. (Made again, it lost the chosen hair.)
                // Only the body's own pieces are counted: in night clothes, with her make-up changed,
                // an outfit holds 22 to 25 of the worn look's 39 pieces and was taken for one without
                // a body, so she went to bed in her first outfit and hair (log of 2026-12-15
                // 08:36:53). Of the 26 body pieces every such outfit holds 21 or more, the real
                // ones without a body 3 or 4.
                let has_body = !hers
                    && pieces.as_ref().is_some_and(|p| {
                        self.wearing_pieces.lock().is_ok_and(|w| {
                            let body = || w.iter().filter(|x| !zrox::is_wearable(x.0) && !look_items::is_chosen_look(x.0));
                            let (of, held) = (body().count(), body().filter(|x| p.contains(x)).count());
                            of > 0 && held * 3 >= of * 2
                        })
                    });
                // With Lucia's parts beside it (an outfit put together while the files were loading):
                // made again without them.
                let mixed = pieces.as_ref().is_some_and(|p| p.iter().filter(|x| LUCIA_PARTS.contains(&x.0)).count() >= 8);
                if has_body && mixed {
                    if let Some(look) = self.clothes_merged(appearance, true) {
                        return Some(look);
                    }
                }
                if has_body {
                    if let (Some(p), Ok(w), Ok(mut c)) = (pieces.as_ref(), self.wearing_pieces.lock(), self.chosen.lock()) {
                        *c = chosen_of(p, &w);
                    }
                    return None;
                }
                if on_merged && !hers {
                    if let Some(look) = self.clothes_merged(appearance, true) {
                        return Some(look);
                    }
                }
                let bodiless = pieces.is_some() && of > 0 && !hers && !has_body && !on_merged;
                // Only merge a bodiless outfit if we have an established base for THIS character
                // and didn't just switch from another NPC (otherwise the previous NPC's leftover
                // hair/accessories get glued onto the new character, e.g. Shirley Baker's hair on Cal).
                let has_merge_base = self.merge_base.lock().is_ok_and(|b| !b.is_empty());
                if bodiless
                    && self.index == 0
                    && has_merge_base
                    && !self.recently_swapped()
                    && !settings::other_kind(0, settings::character_index(0))
                {
                    if let Some(look) = self.clothes_merged(appearance, true) {
                        return Some(look);
                    }
                }
                let through = match mode {
                    Wardrobe::On => !bodiless,
                    _ => !hers && !bodiless,
                };
                if through {
                    return None;
                }
                if bodiless {
                    let id = mem::u32(appearance as usize).unwrap_or(0);
                    if let Ok(mut said) = GUARDED.lock() {
                        if !said.contains(&(id, filed)) && said.len() < 4096 {
                            said.push((id, filed));
                            say(format_args!(
                                "{} wears: the game's outfit id {id:#010x} filed {filed:#010x} holds no body ({held} of the worn look's {of} pieces): the worn look is put on in its place",
                                self.name
                            ));
                        }
                    }
                }
            }
        }
        // A look of kind 1 is one piece the game adds on top of what the ped wears, not an
        // outfit: its id and filed hash are the piece's component and variant (read on
        // 2026-12-06: c23382aa:79928467 and ee2e4ae4:79928467 while a stash bag was carried,
        // asked for some ten times a second; b991af9e:44e21c90 after a grenade, 2026-12-02).
        // It is left to the game. Every version up to alpha 1.1 put the whole worn look in its
        // place: the bag's straps did not show, and a lead in an outfit of the game's wardrobe
        // was back in the character's plain look and hair ("picking up a bag or using
        // parachute/body armour causes the clothes to change back", reported 2026-12-06).
        if mem::u8(appearance as usize + 8).is_some_and(|k| k & 0xf == 1) {
            let id = mem::u32(appearance as usize).unwrap_or(0);
            if let Ok(mut said) = GUARDED.lock() {
                if !said.contains(&(id, filed)) && said.len() < 4096 {
                    said.push((id, filed));
                    say(format_args!("{} wears: a piece the game adds by itself ({id:08x}:{filed:08x}, a look of kind 1) is left to the game", self.name));
                }
            }
            return None;
        }
        if filed as usize == self.filed.load(Relaxed) {
            return None;
        }
        // An outfit of Lucia's own: her clothes on the character's body, if that can be made;
        // else the character's look, as before.
        Some(self.clothes_merged(appearance, false).unwrap_or(self.look.load(Relaxed) as u64))
    }

    /// "Lucia's clothes": for an outfit with Lucia's own body in it, a look put together by the
    /// game's composer from the pieces of the look the lead wears (the character's body and
    /// clothes) and then the outfit's pieces without Lucia's body parts, as the game's wardrobe
    /// adds a garment to what a ped wears. Kept until another outfit is asked for or a session
    /// starts. `None`: off, not such an outfit, or it could not be made.
    /// `rebuilt`: an outfit the game put together on such a look (it holds the character's body
    /// and may hold Lucia's hair back, seen 2026-12-08): made again the same way.
    fn clothes_merged(&self, appearance: u64, rebuilt: bool) -> Option<u64> {
        // Never merge Lucia's female clothes/hair onto a male / cross-gender character (e.g. Cal).
        if self.index != 0
            || self.merge_hold.load(Relaxed)
            || !settings::lucia_clothes()
            || settings::wardrobe(0) == Wardrobe::Off
            || settings::other_kind(0, settings::character_index(0))
        {
            return None;
        }
        let (id, filed) = (mem::u32(appearance as usize)?, mem::u32(appearance as usize + 4)?);
        // The worn look's id and filed hash: another lucia_look makes the outfit again.
        let worn = mem::u64(self.look.load(Relaxed)).unwrap_or(0);
        // An outfit on Lucia's body is made again when the chosen hair or make-up has changed.
        let chosen_mark = if rebuilt {
            0
        } else {
            self.chosen.lock().ok()?.iter().fold(0u64, |h, p| (h ^ u64::from(p.0) ^ (u64::from(p.1) << 32)).wrapping_mul(0x0100_0000_01b3))
        };
        let key = (id, filed, worn ^ chosen_mark);
        if !self.merge_stale.load(Relaxed) {
            if let Some(look) = self.merge_made.lock().ok()?.iter().find(|m| m.0 == key).map(|m| m.1) {
                return Some(look as u64);
            }
        }
        let pieces = look_pieces(appearance)?;
        if !rebuilt && !lucias_body(&pieces) {
            return None;
        }
        // Which piece is clothing and which is the person (head, hair, eyes, skin, body) is read
        // from the Z-ROX item tables (credit: KLVS and Z-ROX), the way the Modmee Character Editor
        // puts Mandy's look on Lucia: from Lucia's outfit only her clothing, from the character's
        // look everything but her clothing. Guessing it from the pieces (2026-12-08) took Lucia's
        // prison bun for clothes and Mandy's necklace for hair.
        let base: Pieces = self.wearing_pieces.lock().ok()?.iter().filter(|p| !zrox::is_wearable(p.0)).copied().collect();
        // An outfit the game put together on her body holds the hair, make-up and nails the player
        // chose for her, in place of those of the worn look: they stay. Without this the worn look's
        // own hair went over every hairstyle chosen at the mirror (log of 2026-12-15).
        let chosen: Pieces = if rebuilt {
            let mut now = chosen_of(&pieces, &base);
            // No hair in it at all: an outfit without her person. What was chosen before stays.
            if !pieces.iter().any(|p| look_items::is_hair(p.0)) {
                let before = self.chosen.lock().map(|c| c.clone()).unwrap_or_default();
                now.extend(before.iter().filter(|b| !pieces.iter().any(|p| p.0 == b.0)).copied());
            }
            if let Ok(mut c) = self.chosen.lock() {
                c.clone_from(&now);
            }
            now
        } else {
            self.chosen.lock().ok()?.clone()
        };
        let other_hair = chosen.iter().any(|p| look_items::is_hair(p.0));
        // Her pieces in no table are kept too, as Modmee does (keep_unknown): the prison jumpsuit
        // afbc682d and 6f49ee5a is in none (seen 2026-12-08). They go first, the character's
        // look over them (her eyes and skin, where Lucia's unknown pieces hold the same place),
        // then Lucia's clothing last: for one place, the game keeps the piece added last.
        let unknown: Pieces = pieces
            .iter()
            .filter(|p| {
                !zrox::is_wearable(p.0)
                    && !zrox::is_identity(p.0)
                    && !LUCIA_BODY.contains(&p.0)
                    && !LUCIA_FACE.contains(&p.0)
                    && !base.iter().any(|b| b.0 == p.0)
                    && !look_items::is_hair(p.0)
                    && !LUCIA_PARTS.contains(&p.0)
                    && !chosen.iter().any(|c| c.0 == p.0)
            })
            .copied()
            .collect();
        let wearable: Pieces = pieces.iter().filter(|p| zrox::is_wearable(p.0)).copied().collect();
        let clothes: Pieces = unknown.iter().chain(wearable.iter()).copied().collect();
        if let Ok(mut b) = self.merge_base.lock() {
            *b = base.clone();
        }
        if base.is_empty() || clothes.is_empty() {
            return None;
        }
        // `merge_base` keeps the whole worn look; only what is put together leaves its hair out.
        let person = base.iter().filter(|p| !(other_hair && look_items::is_hair(p.0)));
        let all: Pieces = unknown.iter().chain(person).chain(chosen.iter()).chain(wearable.iter()).copied().collect();
        let (look, count) = self.compose(&all, filed);
        let out = look.map_or([0u8; 12], |l| {
            let mut b = [0u8; 12];
            mem::bytes(l, &mut b);
            b
        });
        let made = look.is_some();
        let first = self.merge_said.lock().is_ok_and(|mut s| {
            let new = !s.contains(&(id, filed)) && s.len() < 4096;
            if new {
                s.push((id, filed));
            }
            new
        });
        if first {
            say(format_args!(
                "{} wears: Lucia's clothes: her outfit id {id:#010x} filed {filed:#010x} has {} pieces, {} of them her body; {} of the worn look + {} clothes put together into {} pieces: {}; the clothes: {}; chosen hair and make-up: {}",
                self.name,
                pieces.len(),
                pieces.len() - clothes.len(),
                base.len(),
                clothes.len(),
                count,
                if made { format!("the look made is {:02x?}", &out[..]) } else { "no look came of it, the worn look is put on".to_string() },
                shown(&clothes),
                shown(&chosen)
            ));
        }
        let look = look?;
        if let Ok(mut m) = self.merge_made.lock() {
            m.push((key, look));
        }
        Some(look as u64)
    }

    /// A look made by the game's composer from `pieces`, in that order (for one place, the
    /// game keeps the piece added last), and its count of pieces. `filed`: the hash given to
    /// a look the composer leaves without one.
    fn compose(&self, pieces: &[(u32, u32)], filed: u32) -> (Option<usize>, u32) {
        if self.merge_busy.swap(true, Relaxed) {
            return (None, 0);
        }
        let c = composer();
        let mut out = Sixteen([0; 16]);
        let (place, blocks) = (Sixteen([0; 16]), [[0u8; 32]; 2]);
        let mut count = 0u32;
        // SAFETY: as in `base_skin`: on the game's own thread, under the game's lock for its
        // composer, with states that are ours.
        unsafe {
            (c.lock)(c.the_lock);
            // A state of its own for every outfit, kept for the session: emptying a state does
            // not take its pieces away (seen 2026-12-08: each outfit's clothes over the last's),
            // and giving one back unmakes the look a ped still wears (Lucia again in cutscenes).
            if let Ok(mut states) = self.merge_states.lock() {
                if self.merge_stale.swap(false, Relaxed) {
                    for s in states.drain(..) {
                        (c.clear)(s);
                        (c.release)(s);
                    }
                    if let Ok(mut made) = self.merge_made.lock() {
                        made.clear();
                    }
                    self.naked_look.store(0, Relaxed);
                }
                let (mut fresh, mut reused) = (0u32, 0u8);
                if states.len() < 64 {
                    (c.alloc)(&mut fresh, &mut reused, 1);
                }
                if fresh != 0 && fresh != u32::MAX {
                    states.push(fresh);
                    (c.clear)(fresh);
                    for piece in pieces {
                        let pair = [piece.0, piece.1];
                        (c.add)(pair.as_ptr(), fresh, 0, 0);
                    }
                    let entry = (c.entry_of)(fresh) as usize;
                    if entry >= 0x1_0000 && mem::u32(entry + 4).is_some() {
                        if mem::u32(entry + 4) == Some(0) {
                            ((entry + 4) as *mut u32).write_unaligned(filed ^ 0x5a5a_0016);
                        }
                        count = mem::u32(entry + 0x4c).unwrap_or(0);
                        (c.recompute)(entry as u64);
                        (c.make)(out.0.as_mut_ptr(), entry as u64, 1, place.0.as_ptr(), blocks[0].as_ptr(), blocks[1].as_ptr());
                    }
                }
            }
            (c.unlock)(c.the_lock);
        }
        self.merge_busy.store(false, Relaxed);
        if out.0[..8] == [0u8; 8] {
            return (None, count);
        }
        let look: &'static mut [u8; 16] = Box::leak(Box::new([0u8; 16]));
        look[..12].copy_from_slice(&out.0[..12]);
        (Some(look.as_ptr() as usize), count)
    }

    /// "Naked" (`NAKED_KEY`, =): the character's look without any of its
    /// clothing, as the Modmee Character Editor's Naked switch takes clothes off (Z-ROX's
    /// tables: credit KLVS and Z-ROX). Made once a session.
    fn naked_made(&self) -> Option<u64> {
        let have = self.naked_look.load(Relaxed);
        if have != 0 && !self.merge_stale.load(Relaxed) {
            return Some(have as u64);
        }
        // Not in the tables but clothing to the game (Modmee's naked.inc).
        const MORE_CLOTHING: [u32; 4] = [0x016a_3a89, 0xd4e2_c10d, 0x0800_6a1c, 0x9a93_3fc0];
        let bare: Pieces = self.wearing_pieces.lock().ok()?.iter().filter(|p| !zrox::is_wearable(p.0) && !MORE_CLOTHING.contains(&p.0)).copied().collect();
        if bare.is_empty() {
            return None;
        }
        let filed = self.filed.load(Relaxed) as u32;
        let (look, count) = self.compose(&bare, filed);
        say(format_args!("{} wears: naked: {} pieces of the worn look kept, no clothing: {}", self.name, count, if look.is_some() { "made" } else { "could not be made" }));
        let look = look?;
        self.naked_look.store(look, Relaxed);
        Some(look as u64)
    }

    /// EXPERIMENTAL (alpha 1.5), "body: theirs": whether this lead is to be built from the
    /// character's own model, skeleton and all, where otherwise the lead keeps their own model
    /// and wears the character's look. Asked for the other kind (a man for Lucia, a woman for
    /// Jason): on the lead's own skeleton such a look has stretched hands (2026-12-07). What it
    /// costs is not known yet; expected: the game's wardrobe does not fit (every outfit it
    /// puts together is replaced by the look picked), and what the game does by the lead's
    /// model may not happen. Takes effect when the ped is next built (a load). No side effects.
    fn body_theirs(&self) -> bool {
        let key = settings::character(self.index).key;
        settings::body_theirs(self.index)
            && key != 0
            // Never the other lead's model: a ped of it is that lead's.
            && !settings::LEAD_KEYS.contains(&key)
            && !settings::restore()
            && self.other.load(Relaxed) == key
            && self.status.load(Relaxed) == READY
            && self.other_number.load(Relaxed) != NO_MODEL as usize
    }

    /// "Body: theirs": the look to put on a ped of the character's model in place of
    /// `appearance`: the look picked, unless what is asked for is that look, one of the
    /// character's own ordinary looks (the game's own ped of that character keeps its looks),
    /// or a single piece the game adds.
    fn body_worn(&self, appearance: u64) -> Option<u64> {
        let look = self.look.load(Relaxed) as u64;
        if look == 0 || appearance < 0x1_0000 {
            return None;
        }
        if mem::u64(appearance as usize) == mem::u64(look as usize) {
            return None;
        }
        let kind = mem::u8(appearance as usize + 8)? & 0xf;
        let filed = mem::u32(appearance as usize + 4)?;
        if kind == 1 || (kind == 4 && filed as usize == self.filed.load(Relaxed)) {
            return None;
        }
        Some(look)
    }

    /// "Body: theirs": has the game load the look's files for the character's own model, once
    /// a session.
    fn body_files(&self) {
        if self.body_asked.swap(true, Relaxed) {
            return;
        }
        ask_files(self.other_number.load(Relaxed) as u32, self.files_look());
        say(format_args!(
            "{} wears: body: theirs (experimental): the look's files were asked for, for {}'s own model {}",
            self.name,
            settings::character(self.index).name,
            self.other_number.load(Relaxed)
        ));
    }
    /// "Swap places" (alpha 1.3): whether peds of the character this lead plays as are to be
    /// shown as the lead. No side effects: the character is taken elsewhere. Seen working on
    /// 2026-12-06 for Vicki (chapter 2) and Mandy (chapter 1), also while Jason was played:
    /// the game built and dressed the character's ped in one of its ordinary looks, and with
    /// the lead's own default look in its place the ped showed as Lucia.
    fn played(&self) -> bool {
        let key = settings::character(self.index).key;
        settings::swap_places() && !settings::body_theirs(self.index) && key != 0 && !settings::restore() && self.other.load(Relaxed) == key && self.status.load(Relaxed) == READY
    }

    /// "Swap places": the look to put on a ped of the character this lead plays as, in place of
    /// `appearance`: the lead's own default look. Only one of a model's ordinary looks (kind 4)
    /// is replaced, and never the lead's own look again; an outfit the game composed (kind 3)
    /// and a single piece it adds (kind 1) are left as they are.
    fn stand_in(&self, appearance: u64) -> Option<u64> {
        let own = self.own_look.load(Relaxed) as u64;
        if own == 0 || appearance < 0x1_0000 {
            return None;
        }
        if mem::u8(appearance as usize + 8)? & 0xf != 4 || mem::u32(appearance as usize + 4)? == mem::u32(own as usize + 4)? {
            return None;
        }
        Some(own)
    }

    /// "Swap places": remembers a live NPC ped disguised as this lead so it can be restored
    /// back to its own original look when the lead switches to another character or turns off.
    fn remember_swapped_ped(&self, ped: u64, record: usize, number: u32, orig_look: [u8; 16]) {
        if ped < 0x1_0000 || record < 0x1_0000 || ped == local_player() || orig_look[..8] == [0u8; 8] {
            return;
        }
        let Some(gen_val) = ped_pool_gen(ped) else { return };
        let Some(vtable) = mem::u64(ped as usize).filter(|&v| v >= 0x1_0000) else { return };
        if mem::u64(ped as usize + 0x20) != Some(record as u64) {
            return;
        }
        let tp = TrackedPed { ped, vtable, gen_val, record, number, orig_look };
        if let Ok(mut list) = self.swapped_peds.lock() {
            if let Some(existing) = list.iter_mut().find(|x| x.ped == ped) {
                // Keep the original look if it's still the same live ped of the same model.
                if existing.record == record && existing.gen_val == gen_val {
                    existing.vtable = vtable;
                } else {
                    *existing = tp;
                }
            } else {
                if list.len() >= 64 {
                    list.retain(ped_still_matches);
                    if list.len() >= 64 {
                        list.remove(0);
                    }
                }
                list.push(tp);
            }
        }
    }

    /// Attempts to restore one previously-swapped NPC ped back to its own original look.
    /// Returns `true` if restored or no longer alive; `false` if a deferred retry is warranted.
    fn restore_one_ped(&self, tp: &TrackedPed, allow_ask_files: bool) -> bool {
        if !ped_still_matches(tp) {
            return true;
        }
        // Never overwrite an NPC that either lead is currently using for swap_places
        // (also cancels stale deferred retries if the user switched back to this character).
        if LEADS.iter().any(|l| l.played() && l.other_record.load(Relaxed) == tp.record) {
            return true;
        }
        if has_outfit_record(&tp.orig_look) {
            if self.dress_at(tp.ped, tp.orig_look.as_ptr() as usize, "swap places: restored original look") {
                return true;
            }
        }
        if tp.number != NO_MODEL {
            let (fallback, under) = look_of(tp.number, 0);
            if under != 0 && has_outfit_record(&fallback) {
                if self.dress_at(tp.ped, fallback.as_ptr() as usize, "swap places: restored default look") {
                    return true;
                }
            }
            if allow_ask_files {
                let leaked: &'static mut [u8; 16] = Box::leak(Box::new(tp.orig_look));
                ask_files(tp.number, leaked.as_ptr() as usize);
                say(format_args!(
                    "swap places: asked for original look's files for restored NPC model {} (ped {:#x})",
                    tp.number, tp.ped
                ));
                return false;
            }
        }
        false
    }

    /// Restores all world NPC peds previously disguised as this lead whose model record is not
    /// `keep_record` (pass `0` to restore all). Must be called on the game thread (`tick`).
    fn restore_swapped_peds(&self, keep_record: usize) {
        let to_restore: Vec<TrackedPed> = {
            let Ok(mut list) = self.swapped_peds.lock() else { return };
            let mut out = Vec::new();
            list.retain(|tp| {
                if keep_record != 0 && tp.record == keep_record {
                    true
                } else {
                    out.push(*tp);
                    false
                }
            });
            out
        };
        if to_restore.is_empty() {
            return;
        }
        let mut retries = Vec::new();
        for tp in to_restore {
            if !self.restore_one_ped(&tp, true) && ped_still_matches(&tp) {
                retries.push((tp, std::time::Instant::now() + std::time::Duration::from_millis(600), 2u8));
            }
        }
        if !retries.is_empty() {
            if let Ok(mut q) = self.restore_retry.lock() {
                q.extend(retries);
            }
        }
    }

    /// If any story NPC matching the character this lead *now* plays as is already standing in the
    /// world (seen earlier this session), swap them into this lead's look immediately as well.
    fn swap_live_npcs_for_current(&self) {
        if !self.played() {
            return;
        }
        let target_record = self.other_record.load(Relaxed);
        let target_number = self.other_number.load(Relaxed) as u32;
        let own = self.own_look.load(Relaxed);
        if target_record == 0 || own == 0 {
            return;
        }
        let candidates: Vec<TrackedPed> = {
            let Ok(list) = WORLD_NPCS.lock() else { return };
            list.iter().copied().filter(|tp| tp.record == target_record).collect()
        };
        if candidates.is_empty() {
            return;
        }
        let mut asked = false;
        for mut tp in candidates {
            if !ped_still_matches(&tp) {
                continue;
            }
            if !asked {
                self.stand_in_files();
                asked = true;
            }
            if tp.number == NO_MODEL {
                tp.number = target_number;
            }
            if self.dress_at(tp.ped, own, "swap places: live NPC dressed as lead") {
                self.remember_swapped_ped(tp.ped, tp.record, tp.number, tp.orig_look);
            }
        }
    }

    /// "Swap places": has the game load the lead's own look's files for the character's model,
    /// once a session.
    fn stand_in_files(&self) {
        let (number, own) = (self.other_number.load(Relaxed), self.own_look.load(Relaxed));
        if number == NO_MODEL as usize || own == 0 || self.stand_in_asked.swap(true, Relaxed) {
            return;
        }
        ask_files(number as u32, own);
        say(format_args!(
            "swap places: {}'s own look's files were asked for, for {}'s model {number}",
            self.name,
            settings::character(self.index).name
        ));
    }

    /// How many pieces of the look the lead wears `pieces` holds, and how many that look has.
    fn of_worn(&self, pieces: &[(u32, u32)]) -> (usize, usize) {
        match self.wearing_pieces.lock() {
            Ok(worn) => (worn.iter().filter(|p| pieces.contains(p)).count(), worn.len()),
            Err(_) => (0, 0),
        }
    }

    /// Reads the pieces of the look the lead now wears, for the guard, and writes them down.
    fn note_pieces(&self, look: usize, _who: &str) {
        let pieces = look_pieces(look as u64).unwrap_or_default();
        if let Ok(mut held) = self.wearing_pieces.lock() {
            *held = pieces;
        }
    }
}
/// The lead whose model record is `record`, if the game's map has that lead yet.
fn lead_of_record(record: u64) -> Option<&'static Lead> {
    LEADS.iter().find(|l| l.known() && l.record.load(Relaxed) as u64 == record)
}

static PLACES_SAID: AtomicU64 = AtomicU64::new(0);

/// "Swap places": a ped of the character a lead plays as is dressed (`ped` its address) or built
/// (`ped` 0): the appearance in `rdx` is replaced by the lead's own default look where
/// [`Lead::stand_in`] says so. Every request is written down, the first 3000 of a run.
fn swap_in(lead: &Lead, regs: &mut Regs, what: &str, ped: u64) {
    let appearance = regs.rdx;
    let stand_in = lead.stand_in(appearance);
    let other_record = lead.other_record.load(Relaxed);
    let other_number = lead.other_number.load(Relaxed) as u32;
    if stand_in.is_some() {
        lead.stand_in_files();
        if let Some(orig_look) = read_look12(appearance) {
            if ped == 0 {
                if let Ok(mut pending) = lead.pending_built_orig.lock() {
                    *pending = Some((other_record, other_number, orig_look, std::time::Instant::now()));
                }
            } else {
                lead.remember_swapped_ped(ped, other_record, other_number, orig_look);
            }
        }
    } else if ped != 0 && appearance >= 0x1_0000 {
        // Follow-up `outfit_entered` milliseconds after `build_entered` already replaced the look
        // with the lead's own look: pair the live ped pointer with the stashed original look.
        let own = lead.own_look.load(Relaxed);
        if own != 0 && mem::u32(appearance as usize + 4) == mem::u32(own + 4) {
            let stashed = lead.pending_built_orig.lock().ok().and_then(|mut p| {
                let take = p.as_ref().is_some_and(|(rec, _, _, at)| {
                    *rec == other_record && at.elapsed() < std::time::Duration::from_secs(5)
                });
                if take { p.take().map(|(_, num, look, _)| (num, look)) } else { None }
            });
            let (num, orig_look) = stashed.unwrap_or_else(|| {
                let (fallback, _) = if other_number != NO_MODEL { look_of(other_number, 0) } else { ([0u8; 16], 0) };
                (other_number, fallback)
            });
            lead.remember_swapped_ped(ped, other_record, num, orig_look);
        }
    }
    if PLACES_SAID.fetch_add(1, Relaxed) < 3000 {
        let who = settings::character(lead.index).name;
        if appearance < 0x1_0000 {
            say(format_args!("swap places: a ped of {who}'s model is {what} with no look given: left as it is (ped {ped:#x})"));
        } else {
            say(format_args!(
                "swap places: a ped of {who}'s model is {what} {} (look id {:#010x} filed {:#010x} kind {:#010x}; ped {ped:#x}; asked from game+{:#x})",
                if stand_in.is_some() { format!("as {}, in {}'s own default look", lead.name, lead.name) } else { "in a look left as it is".to_string() },
                mem::u32(appearance as usize).unwrap_or(0),
                mem::u32(appearance as usize + 4).unwrap_or(0),
                mem::u32(appearance as usize + 8).unwrap_or(0),
                regs.ret.wrapping_sub(BASE.load(Relaxed) as u64)
            ));
        }
    }
    if let Some(own) = stand_in {
        regs.rdx = own;
    }
}

/// Whether `pieces` hold one of Lucia's own body parts.
fn lucias_body(pieces: &[(u32, u32)]) -> bool {
    pieces.iter().any(|(component, _)| LUCIA_BODY.contains(component))
}

/// Whether every one of `pieces` is in an outfit read this session that holds Lucia's own body:
/// a part of her own outfit (her head alone, for one), not an outfit made as someone else.
fn part_of_hers(pieces: &[(u32, u32)]) -> bool {
    let Ok(seen) = PIECES_SEEN.lock() else {
        return false;
    };
    seen.iter().any(|(_, whole)| whole.as_ref().is_some_and(|w| lucias_body(w) && pieces.iter().all(|p| w.contains(p))))
}

/// A look's pieces as text for the log: `component:wardrobe` in hex.
fn shown(pieces: &[(u32, u32)]) -> String {
    pieces.iter().map(|(c, w)| format!("{c:08x}:{w:08x}")).collect::<Vec<_>>().join(" ")
}

/// The pieces of the look at `asked` ({component, wardrobe} pairs), opened with the game's own
/// composer under its lock: a state of our own, emptied, the look added, its entry read (the
/// count at `+0x4c`, the pairs behind `+0x50`), the state emptied and given back. Kept for the
/// session by look id and filed hash, and written to the log the first time. `None`: the look
/// could not be read.
fn look_pieces(asked: u64) -> Option<Pieces> {
    let (Some(id), Some(filed)) = (mem::u32(asked as usize), mem::u32(asked as usize + 4)) else {
        return None;
    };
    if let Ok(seen) = PIECES_SEEN.lock() {
        if let Some((_, pieces)) = seen.iter().find(|s| s.0 == (id, filed)) {
            return pieces.clone();
        }
    }
    type Alloc = unsafe extern "C" fn(*mut u32, *mut u8, u8);
    type OnState = unsafe extern "C" fn(u32);
    type AddLook = unsafe extern "C" fn(u32, *const u8, u8, u32) -> u8;
    type Get = unsafe extern "C" fn(u32) -> u64;
    type Lock = unsafe extern "C" fn(usize);
    // SAFETY: the game's routines (see playermodel.rs), with the arguments read for them.
    let (alloc, release, clear, add_look, get, lock, unlock): (Alloc, OnState, OnState, AddLook, Get, Lock, Lock) = unsafe {
        (
            std::mem::transmute(at(0x01ad_8d40)),
            std::mem::transmute(at(0x01ad_8a70)),
            std::mem::transmute(at(0x0277_50b0)),
            std::mem::transmute(at(0x0277_5560)),
            std::mem::transmute(at(0x0277_2490)),
            std::mem::transmute(at(0x0000_4b40)),
            std::mem::transmute(at(0x04d9_dab0)),
        )
    };
    let the_lock = at(0x0789_5ab8);
    let (mut state, mut reused) = (0u32, 0u8);
    let mut pieces: Option<Pieces> = None;
    // SAFETY: on the game's own thread, at a request to dress a lead; the lock is taken and
    // left as the game's composing routine does, and the state is ours until given back.
    unsafe {
        lock(the_lock);
        alloc(&mut state, &mut reused, 1);
        if state != 0 && state != u32::MAX {
            clear(state);
            add_look(state, asked as *const u8, 0, 0);
            let entry = get(state) as usize;
            if entry >= 0x1_0000 {
                if let (Some(count), Some(pairs)) = (mem::u32(entry + 0x4c).filter(|n| *n <= 128), mem::u64(entry + 0x50)) {
                    pieces = (0..count as usize)
                        .map(|i| Some((mem::u32(pairs as usize + i * 8)?, mem::u32(pairs as usize + i * 8 + 4)?)))
                        .collect();
                }
            }
            clear(state);
            release(state);
        }
        unlock(the_lock);
    }
    say(format_args!(
        "pieces of look id {id:#010x} filed {filed:#010x} kind {:#010x}: {}",
        mem::u32(asked as usize + 8).unwrap_or(0),
        match &pieces {
            Some(p) => format!("{} (Lucia's own body among them: {}): {}", p.len(), lucias_body(p), shown(p)),
            None => "could not be read".to_string(),
        }
    ));
    if let Ok(mut seen) = PIECES_SEEN.lock() {
        if seen.len() < 4096 {
            seen.push(((id, filed), pieces.clone()));
        }
    }
    pieces
}
/// The game's composer, as the base skin calls it (addresses read on 2026-12-02 and 03; the
/// test builds 0.5.3 to 0.5.6 made looks with it): a state is given (`alloc`) and given back
/// (`release`), emptied (`clear`), has one piece added (`add`); its entry (`entry_of`: the
/// look's 12 bytes at `+0`, the count of pieces at `+0x4c`, the pairs behind `+0x50`) is
/// recomputed (`recompute`) and made into a look (`make`). All under the game's lock for it.
struct Composer {
    alloc: unsafe extern "C" fn(*mut u32, *mut u8, u8),
    release: unsafe extern "C" fn(u32),
    clear: unsafe extern "C" fn(u32),
    add: unsafe extern "C" fn(*const u32, u32, u8, u8) -> u8,
    entry_of: unsafe extern "C" fn(u32) -> u64,
    recompute: unsafe extern "C" fn(u64),
    make: unsafe extern "C" fn(*mut u8, u64, u8, *const u8, *const u8, *const u8),
    lock: unsafe extern "C" fn(usize),
    unlock: unsafe extern "C" fn(usize),
    the_lock: usize,
}

fn composer() -> Composer {
    // SAFETY: the game's routines named above, each with the signature read for it.
    unsafe {
        Composer {
            alloc: std::mem::transmute(at(0x01ad_8d40)),
            release: std::mem::transmute(at(0x01ad_8a70)),
            clear: std::mem::transmute(at(0x0277_50b0)),
            add: std::mem::transmute(at(0x01d8_e120)),
            entry_of: std::mem::transmute(at(0x0277_2490)),
            recompute: std::mem::transmute(at(0x0277_43b0)),
            make: std::mem::transmute(at(0x007a_0e80)),
            lock: std::mem::transmute(at(0x0000_4b40)),
            unlock: std::mem::transmute(at(0x04d9_dab0)),
            the_lock: at(0x0789_5ab8),
        }
    }
}

#[repr(C, align(16))]
struct Sixteen([u8; 16]);

fn wears_said(lead: &Lead, what: &str, appearance: u64, ped: u64, asker: u64) {
    let n = WEARS_SAID.fetch_add(1, Relaxed);
    if n >= 20_000 {
        return;
    }
    say(format_args!(
        "{} wears: {what} (look id {:#010x} filed {:#010x} kind {:#010x}; ped {ped:#x}; asked from game+{:#x}; time {})",
        lead.name,
        mem::u32(appearance as usize).unwrap_or(0),
        mem::u32(appearance as usize + 4).unwrap_or(0),
        mem::u32(appearance as usize + 8).unwrap_or(0),
        asker.wrapping_sub(BASE.load(Relaxed) as u64),
        n + 1
    ));
}

/// The characters the leads wear are taken, and their looks' files asked for, at the first
/// request to dress or build ANY ped, not only one of a lead's own model. The built-in mod and
/// alpha 4.0 did so (their `wears_ready` ran before the ped was looked at); 0.5.0 to alpha 1.0
/// took a character when the lead's own ped was first built, and the game then put the save's
/// outfit together half a second later from a look not loaded yet: 13, then 20 of Vicki's 35
/// pieces, no body, the wardrobe's things lost (own tests of 2026-12-05: the same save gave 37
/// pieces under the built-in mod and alpha 4.0, 22 under alpha 1.0).
fn ready_early() {
    if settings::restore() {
        return;
    }
    for lead in &LEADS {
        let key = settings::character(lead.index).key;
        // Only once both models are in the game's map: `take` gives a character up for good
        // when it is not found.
        if key != 0 && lead.other.load(Relaxed) != key && lead.known() && lookup(key).is_some() {
            let _ = lead.wearing();
        }
        lead.skin_again();
    }
}

/// Entry of the routine that dresses a ped that exists: `rcx` the ped, `rdx` the appearance.
unsafe extern "C" fn outfit_entered(regs: *mut Regs) {
    let regs = unsafe { &mut *regs };
    if regs.rcx < 0x1_0000 {
        return;
    }
    ready_early();
    let record = mem::u64(regs.rcx as usize + 0x20);
    let Some(lead) = record.and_then(lead_of_record) else {
        // "Body: theirs": a ped of the character's own model, which the lead is built from.
        if let Some(lead) = record.and_then(|r| LEADS.iter().find(|l| l.body_theirs() && r != 0 && l.other_record.load(Relaxed) as u64 == r)) {
            if let Some(look) = lead.body_worn(regs.rdx) {
                lead.body_files();
                wears_said(lead, "body: theirs: dressed in the look picked", regs.rdx, regs.rcx, regs.ret);
                regs.rdx = look;
            }
            return;
        }
        // Record story NPCs seen in their own genuine look so live `swap_places` can swap/restore them.
        if let Some(rec) = record {
            note_world_npc(regs.rcx, rec as usize, regs.rdx);
        }
        // "Swap places": a ped of the character a lead plays as.
        if let Some(lead) = record.and_then(|r| LEADS.iter().find(|l| l.played() && r != 0 && l.other_record.load(Relaxed) as u64 == r)) {
            let ped = regs.rcx;
            swap_in(lead, regs, "dressed", ped);
        }
        return;
    };
    lead.remember_live_ped(regs.rcx);
    game_view_at_dress(lead, regs.rdx);
    let wearing = lead.wearing();
    match lead.worn(regs.rdx) {
        Some(look) => {
            lead.files_this_session(look);
            if lead.merge_made.lock().is_ok_and(|m| m.iter().any(|l| l.1 as u64 == look)) {
                lead.merge_current.store(look as usize, Relaxed);
                if let Ok(mut redo) = lead.merge_redo.lock() {
                    let vtable = mem::u64(regs.rcx as usize).unwrap_or(0);
                    *redo = Some((look as usize, std::time::Instant::now() + std::time::Duration::from_millis(1500), 2, regs.rcx, vtable));
                }
            }
            wears_said(lead, if wearing { "dressed in the other look" } else { "dressed in their own default look" }, regs.rdx, regs.rcx, regs.ret);
            regs.rdx = look;
        }
        None if wearing => wears_said(lead, "dressed in a look left as it is", regs.rdx, regs.rcx, regs.ret),
        None => {}
    }
}

/// Before the dress call in the game's wrapper: a repeat of the last replaced request for the
/// same ped is answered "done" (`rax` = 1) and left out so the game cannot get stuck in an
/// infinite ~0.85s re-dress flicker loop.
unsafe extern "C" fn dress_called(regs: *mut Regs) {
    let regs = unsafe { &mut *regs };
    regs.rax = 0;
    if regs.rcx < 0x1_0000 {
        return;
    }
    let Some(lead) = mem::u64(regs.rcx as usize + 0x20).and_then(lead_of_record) else {
        return;
    };
    let Some(replacement) = lead.worn(regs.rdx) else {
        return;
    };
    let mut look = [0u8; 12];
    if !mem::bytes(regs.rdx as usize, &mut look) {
        return;
    }
    let repl_key = mem::u64(replacement as usize).unwrap_or(0);
    let asked = (regs.rcx, look, regs.r8 as u8, regs.r9 as u32, repl_key);
    let now = std::time::Instant::now();
    let Ok(mut last) = WEARS_LAST.lock() else {
        return;
    };
    // Kind-1/4 single-piece/default repeats are filtered immediately within 1s (grenade/bag loop).
    // Kind-3 composed outfits: let the first two identical calls through so wardrobe/shop loads
    // never hang waiting for an outfit, then suppress calls #3+ of the exact same (ped, asked,
    // replacement) within 3s to stop the game's ~0.85s script ping-pong flicker loop!
    let composed = look[8] & 0xf == 3;
    let streak = if let Some((before, when, count)) = last.as_ref() {
        let elapsed = now.duration_since(*when);
        let window = if composed { COMPOSED_LOOP_WINDOW } else { WEARS_RUN };
        if *before == asked && elapsed < window {
            let next_count = count.saturating_add(1);
            if !composed || next_count >= 2 {
                regs.rax = 1;
                let n = WEARS_SKIPPED.fetch_add(1, Relaxed) + 1;
                if n == 1 || (composed && next_count == 2) || n % 1000 == 0 {
                    say(format_args!(
                        "{} wears: suppressed repeat {} dress request for ped {:#x} (streak {}, {n} total)",
                        lead.name,
                        if composed { "composed-outfit flicker-loop" } else { "single-piece" },
                        regs.rcx,
                        next_count
                    ));
                }
            }
            next_count
        } else {
            0
        }
    } else {
        0
    };
    *last = Some((asked, now, streak));
}

/// Entry of the routine that builds a ped dressed: `ecx` the model number, `rdx` the appearance.
unsafe extern "C" fn build_entered(regs: *mut Regs) {
    let regs = unsafe { &mut *regs };
    ready_early();
    let number = (regs.rcx as u32 & NO_MODEL) as usize;
    let Some(lead) = LEADS.iter().find(|l| l.known() && l.number.load(Relaxed) == number) else {
        // "Swap places": a ped of the character a lead plays as.
        if let Some(lead) = LEADS.iter().find(|l| l.played() && number != NO_MODEL as usize && l.other_number.load(Relaxed) == number) {
            swap_in(lead, regs, "built", 0);
        }
        return;
    };
    lead.remember_live_ped(regs.rcx);
    let wearing = lead.wearing();
    if !(wearing && lead.body_theirs()) {
        // Built as themselves, or in a look on their own model: nothing of theirs stays lent.
        body_give_back(Some(lead.index), false);
    }
    own_moves(lead, !(wearing && lead.body_theirs()) && !settings::restore());
    if wearing && lead.body_theirs() {
        // "Body: theirs": the model's number is the character's, the look the one picked.
        let (other, look) = (lead.other_number.load(Relaxed) as u64, lead.look.load(Relaxed) as u64);
        lead.body_files();
        body_lend(lead);
        wears_said(lead, "body: theirs (experimental): built from the character's own model, in the look picked", regs.rdx, 0, regs.ret);
        regs.rcx = (regs.rcx & !u64::from(NO_MODEL)) | other;
        if look != 0 {
            regs.rdx = look;
        }
        return;
    }
    let naked = lead.naked_look.load(Relaxed) as u64;
    if wearing && lead.index == 0 && lead.naked.load(Relaxed) && naked != 0 {
        wears_said(lead, "built in the naked look (a copy of her, for a cutscene)", regs.rdx, 0, regs.ret);
        regs.rdx = naked;
        return;
    }
    let current = lead.merge_current.load(Relaxed) as u64;
    if wearing && current != 0 && lead.index == 0 && settings::lucia_clothes() && !lead.merge_stale.load(Relaxed) {
        wears_said(lead, "built in the Lucia's-clothes look she wears now (a copy of her, for a cutscene)", regs.rdx, 0, regs.ret);
        regs.rdx = current;
        return;
    }
    lead.merge_hold.store(current == 0, Relaxed);
    let worn = lead.worn(regs.rdx);
    lead.merge_hold.store(false, Relaxed);
    if let Some(look) = worn {
        lead.files_this_session(look);
        wears_said(lead, if wearing { "built in the other look" } else { "built in their own default look" }, regs.rdx, 0, regs.ret);
        regs.rdx = look;
    }
}

/// Entry of the make-the-player routine (a session starts): the looks' files are asked for anew.
unsafe extern "C" fn create_entered(_regs: *mut Regs) {
    if IN_TICK.load(Relaxed) {
        return;
    }
    FINISHES_SAID.store(0, Relaxed);
    FROM_STATE_SAID.store(0, Relaxed);
    MERGES_SAID.store(0, Relaxed);
    KEPT_OUT_SAID.store(0, Relaxed);
    KEPT_STATE.store(0, Relaxed);
    if let Ok(mut view) = GAME_VIEW.lock() {
        *view = [None, None];
    }
    if let Ok(mut pending) = PENDING_BODY.lock() {
        *pending = [None, None];
    }
    if let Ok(mut from) = COMPOSED_FROM.lock() {
        from.clear();
    }
    VIEW_SAID.store(0, Relaxed);
    for lead in &LEADS {
        lead.reset_session(false);
    }
    PRESETS_DUE.store(true, Relaxed);
    PRESETS_STEADY.store(0, Relaxed);
    crate::profile::new_session();
    if let Ok(mut last) = WEARS_LAST.lock() {
        *last = None;
    }
    if let Ok(mut seen) = PIECES_SEEN.lock() {
        seen.clear();
    }
    if let Ok(mut said) = GUARDED.lock() {
        said.clear();
    }
    if let Ok(mut npcs) = WORLD_NPCS.lock() {
        npcs.clear();
    }
}

/// The key that switches "Naked" on and off: `=` (the OEM plus key, `=` on AZERTY and QWERTY).
const NAKED_KEY: i32 = windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_OEM_PLUS as i32;
static NAKED_KEY_DOWN: AtomicBool = AtomicBool::new(false);

/// "Naked", from the every-frame hook: a press of `NAKED_KEY` while the game's window is in
/// front takes Mandy's clothes off, the next one puts the outfit she wore back on.
fn naked_key(lead: &Lead) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    if crate::ui::picking() || crate::ui::capturing() {
        return;
    }
    // SAFETY: plain Win32 queries.
    let down = unsafe { GetAsyncKeyState(NAKED_KEY) } as u16 & 0x8000 != 0;
    if NAKED_KEY_DOWN.swap(down, Relaxed) || !down {
        return;
    }
    let mut pid = 0u32;
    // SAFETY: as above; `pid` is ours.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid) };
    if pid != std::process::id() || !lead.wearing() {
        return;
    }
    if !lead.naked.load(Relaxed) {
        let Some(look) = lead.naked_made() else { return };
        lead.naked.store(true, Relaxed);
        say(format_args!("{} wears: naked on (=)", lead.name));
        if !lead.dress_player(look as usize, "the naked look") {
            lead.naked_retry.store(300, Relaxed);
        }
    } else {
        lead.naked.store(false, Relaxed);
        lead.naked_retry.store(0, Relaxed);
        let back = match lead.merge_current.load(Relaxed) {
            0 => lead.look.load(Relaxed),
            current => current,
        };
        say(format_args!("{} wears: naked off (=)", lead.name));
        lead.dress_player(back, "the outfit she wore");
    }
}

/// Before the game's every-frame removal of peds, on its own thread: acts on a change of a
/// lead's character or look, or of the mod on/off.
unsafe extern "C" fn tick(_regs: *mut Regs) {
    if TICKS.fetch_add(1, Relaxed) == 0 {
        say(format_args!("the every-frame hook runs"));
    }
    if IN_TICK.swap(true, Relaxed) {
        return;
    }
    naked_key(&LEADS[0]);
    for lead in &LEADS {
        // The base skin, made a moment ago and not taken in that frame: asked again, every
        // tenth frame, until it is taken or the count runs out.
        let left = lead.skin_retry.load(Relaxed);
        if left > 0 {
            lead.skin_retry.store(left - 1, Relaxed);
            if left % 10 == 0 && lead.skin_worn.load(Relaxed) && lead.dress_player(lead.look.load(Relaxed), "the base skin, again") {
                lead.skin_retry.store(0, Relaxed);
            }
        }
        // The naked look, refused while its files loaded: asked again, every fifth frame.
        let left = lead.naked_retry.load(Relaxed);
        if left > 0 {
            lead.naked_retry.store(left - 1, Relaxed);
            let naked = lead.naked_look.load(Relaxed);
            if !lead.naked.load(Relaxed) || naked == 0 {
                lead.naked_retry.store(0, Relaxed);
            } else if left % 5 == 0 && lead.dress_player(naked, "the naked look, again") {
                lead.naked_retry.store(0, Relaxed);
            }
        }
        // A Lucia's-clothes look, put on again while it is still the one she wears.
        let due = lead.merge_redo.lock().ok().and_then(|mut r| match *r {
            Some((look, at, left, ped, vtable)) if std::time::Instant::now() >= at => {
                *r = (left > 1).then(|| (look, at + std::time::Duration::from_millis(2500), left - 1, ped, vtable));
                Some((look, ped, vtable))
            }
            _ => None,
        });
        if let Some((look, ped, vtable)) = due {
            if lead.wearing() && !lead.naked.load(Relaxed) && lead.merge_current.load(Relaxed) == look {
                lead.dress_again(ped, vtable, look, "the Lucia's-clothes look, again (its files loaded by now)");
            }
        }
        // Deferred retry for `dress_player` when a newly-chosen character's files needed a moment to stream.
        let due_dress = lead.dress_retry.lock().ok().and_then(|mut r| match *r {
            Some((look, tag, at, left)) if std::time::Instant::now() >= at => {
                *r = (left > 1).then(|| (look, tag, at + std::time::Duration::from_millis(700), left - 1));
                Some((look, tag))
            }
            _ => None,
        });
        if let Some((look, tag)) = due_dress {
            if mem::u64(look) == Some(tag) && lead.dress_player(look, "deferred dress retry") {
                if let Ok(mut r) = lead.dress_retry.lock() {
                    *r = None;
                }
            }
        }
        // Deferred retries to restore previously swapped NPCs once their original files finish loading.
        let due_restores: Vec<(TrackedPed, u8)> = lead
            .restore_retry
            .lock()
            .ok()
            .map(|mut q| {
                let now_t = std::time::Instant::now();
                let mut due = Vec::new();
                q.retain(|(tp, at, left)| {
                    if now_t >= *at {
                        due.push((*tp, *left));
                        false
                    } else {
                        true
                    }
                });
                due
            })
            .unwrap_or_default();
        for (tp, left) in due_restores {
            if !lead.restore_one_ped(&tp, false) && left > 1 && ped_still_matches(&tp) {
                if let Ok(mut q) = lead.restore_retry.lock() {
                    q.push((tp, std::time::Instant::now() + std::time::Duration::from_millis(800), left - 1));
                }
            }
        }
        // React live when `swap_places` is toggled on/off while playing as the same character.
        let sp_now = settings::swap_places();
        let sp_prev = lead.swap_places_seen.swap(sp_now, Relaxed);
        if sp_prev && !sp_now {
            lead.restore_swapped_peds(0);
        } else if !sp_prev && sp_now && lead.played() {
            lead.swap_live_npcs_for_current();
        }
        // PR #23: when Wardrobe is turned back ON, clear any stale composer state lock and base-skin retry.
        let w_on = settings::wardrobe(lead.index) != Wardrobe::Off;
        let w_prev = lead.wardrobe_on_seen.swap(w_on, Relaxed);
        if !w_prev && w_on {
            clear_kept_state(lead.index);
            lead.skin_retry.store(0, Relaxed);
        }
        let key = settings::character(lead.index).key;
        let now = (key, settings::look(lead.index), settings::restore() || key == 0);
        let now_id_key = if now.2 { 0 } else { now.0 };
        let previewing = crate::ui::previewing();
        let before = {
            let Ok(mut seen) = lead.seen.lock() else { continue };
            seen.replace(now)
        };
        // What the run started with is no change; seed `committed` on the first frame.
        let Some(before) = before else {
            if let Ok(mut c) = lead.committed.lock() {
                *c = Some(now_id_key);
            }
            continue;
        };
        let committed_from = if !previewing {
            lead.committed.lock().ok().and_then(|mut c| {
                let prev = c.unwrap_or(now_id_key);
                if prev != now_id_key {
                    *c = Some(now_id_key);
                    Some(prev)
                } else {
                    None
                }
            })
        } else {
            None
        };
        if before == now {
            // Confirming a `Tab`/`LB` preview keeps `before == now` while `previewing` drops to false:
            // run Instant Wardrobe / Wardrobe Profiles for `committed_from -> now_id_key` now.
            if let Some(from) = committed_from {
                let outgoing = outgoing_slots(lead.index);
                lead.switched(from, now_id_key, outgoing, true);
            }
            continue;
        }
        let who = settings::character(lead.index).name;
        let outgoing = if let Some(_) = committed_from { outgoing_slots(lead.index) } else { None };
        if now.2 {
            if !before.2 {
                say(format_args!("{} is now as the game has them ({})", lead.name, if settings::restore() { "the mod is OFF" } else { "no character chosen" }));
                lead.take_off();
                if let Some(from) = committed_from {
                    lead.switched(from, 0, outgoing, true);
                }
            }
        } else {
            say(format_args!("{} now plays as {who}, look {}", lead.name, now.1));
            if lead.wearing() {
                let dressed = lead.put_on();
                lead.restore_swapped_peds(lead.other_record.load(Relaxed));
                lead.swap_live_npcs_for_current();
                if let Some(from) = committed_from {
                    lead.switched(from, now_id_key, outgoing, dressed);
                }
            } else {
                // The character cannot be worn: not left in the one before.
                lead.take_off();
                if let Some(from) = committed_from {
                    lead.switched(from, now_id_key, outgoing, false);
                }
            }
        }
    }
    presets_tick();
    emptied_check();
    guard_tick();
    IN_TICK.store(false, Relaxed);
}

// ---- Composer state hooks (from Protagonist Swap 2.4/2.5): keep Wardrobe OFF pure & feed Guard ----

const ADD_PIECE: usize = 0x01d8_e120;
const ADD_PIECE_PROLOGUE: [u8; 16] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28];
const FINISH_STATE: usize = 0x0277_3c10;
const FINISH_STATE_PROLOGUE: [u8; 19] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xA8, 0x00, 0x00, 0x00];
const MERGE_STATES: usize = 0x027a_4e60;
const FROM_STATE: usize = 0x0277_82f0;
const FROM_STATE_PROLOGUE: [u8; 13] = [0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x80, 0x00, 0x00, 0x00];

static KEPT_STATE: AtomicU64 = AtomicU64::new(0);
static NEUTRAL: [std::sync::atomic::AtomicU32; 2] = [std::sync::atomic::AtomicU32::new(0), std::sync::atomic::AtomicU32::new(0)];
static KEPT_OUT_SAID: AtomicU64 = AtomicU64::new(0);
static FINISHES_SAID: AtomicU64 = AtomicU64::new(0);
static FROM_STATE_SAID: AtomicU64 = AtomicU64::new(0);
static MERGES_SAID: AtomicU64 = AtomicU64::new(0);

static GAME_VIEW: Mutex<[Option<(Pieces, Pieces)>; 2]> = Mutex::new([None, None]);
static COMPOSED_FROM: Mutex<Vec<(u32, Pieces)>> = Mutex::new(Vec::new());
static PENDING_BODY: Mutex<[Option<Pieces>; 2]> = Mutex::new([None, None]);
static VIEW_SAID: AtomicU64 = AtomicU64::new(0);

fn clear_kept_state(index: usize) {
    if (KEPT_STATE.load(Relaxed) >> 32) as usize == index + 1 {
        KEPT_STATE.store(0, Relaxed);
    }
}

fn state_items(entry: usize) -> Pieces {
    let (Some(count), Some(pairs)) = (mem::u32(entry + 0x4c).filter(|n| *n <= 255), mem::u64(entry + 0x50)) else {
        return Vec::new();
    };
    (0..count as usize)
        .filter_map(|i| Some((mem::u32(pairs as usize + i * 8)?, mem::u32(pairs as usize + i * 8 + 4)?)))
        .collect()
}

unsafe extern "C" fn piece_added(regs: *mut Regs) {
    let regs = unsafe { &mut *regs };
    let piece = (mem::u32(regs.rcx as usize).unwrap_or(0), mem::u32(regs.rcx as usize + 4).unwrap_or(0));
    let guarded = KEPT_STATE.load(Relaxed);
    if guarded != 0 && regs.rdx as u32 == guarded as u32 && NEUTRAL[0].load(Relaxed) != 0 {
        let lead = &LEADS[((guarded >> 32) as usize).saturating_sub(1).min(LEADS.len() - 1)];
        let held = lead.wearing_pieces.lock().map(|worn| worn.contains(&piece)).unwrap_or(true);
        if !held {
            if KEPT_OUT_SAID.fetch_add(1, Relaxed) < 60 {
                let from = regs.ret.wrapping_sub(BASE.load(Relaxed) as u64);
                say(format_args!(
                    "{} wears: kept out extra piece {:08x}:{:08x} on state {:#x} (game+{from:#x}) while wardrobe is OFF",
                    lead.name, piece.0, piece.1, regs.rdx as u32
                ));
            }
            regs.rcx = NEUTRAL.as_ptr() as u64;
        }
    }
}

unsafe extern "C" fn state_finished(regs: *mut Regs) {
    let regs = unsafe { &*regs };
    let handle = regs.rcx as u32;
    let list = |at: u64| {
        (
            mem::u32(at as usize + 4).unwrap_or(0).min(8) as usize,
            mem::u64(at as usize + 8).unwrap_or(0) as usize,
        )
    };
    let (ids, ids_at) = list(regs.rdx);
    let listed: Vec<u32> = (0..ids).filter_map(|i| mem::u32(ids_at + i * 4)).collect();
    let _ = FINISHES_SAID.fetch_add(1, Relaxed);
    fit_states(handle, regs.ret, &listed, "finish");
}

unsafe extern "C" fn states_merged(regs: *mut Regs) {
    let regs = unsafe { &*regs };
    let count = mem::u32(regs.rdx as usize + 4).unwrap_or(0).min(8) as usize;
    let at = mem::u64(regs.rdx as usize + 8).unwrap_or(0) as usize;
    let ids: Vec<u32> = (0..count).filter_map(|i| mem::u32(at + i * 4)).collect();
    fit_states(regs.rcx as u32, regs.ret, &ids, "merge");
}

fn fit_states(new: u32, ret: u64, ids: &[u32], what: &str) {
    if ids.is_empty() {
        return;
    }
    let c = composer();
    let items_of = |id: u32| -> Pieces {
        let entry = unsafe {
            (c.lock)(c.the_lock);
            let entry = (c.entry_of)(id) as usize;
            (c.unlock)(c.the_lock);
            entry
        };
        if entry < 0x1_0000 { Vec::new() } else { state_items(entry) }
    };
    let base = items_of(ids[0]);
    if settings::restore() || base.is_empty() {
        return;
    }
    if let Ok(mut from) = COMPOSED_FROM.lock() {
        from.retain(|f| f.0 != new);
        if from.len() >= 16 {
            from.remove(0);
        }
        from.push((new, base.clone()));
    }
    let over = *ids.get(1).unwrap_or(&ids[0]);
    for lead in &LEADS {
        if !lead.known() || !lead.wearing() || (settings::wardrobe(lead.index) != Wardrobe::Off && !lead.body_theirs()) {
            continue;
        }
        let worn: Pieces = lead.wearing_pieces.lock().map(|p| p.clone()).unwrap_or_default();
        let held = base.iter().filter(|p| worn.contains(p)).count();
        if worn.is_empty() || held * 3 < base.len() * 2 {
            continue;
        }
        let stale = held != base.len();
        NEUTRAL[0].store(worn[0].0, Relaxed);
        NEUTRAL[1].store(worn[0].1, Relaxed);
        KEPT_STATE.store(u64::from(new) | ((lead.index as u64 + 1) << 32), Relaxed);
        unsafe {
            if stale {
                (c.clear)(ids[0]);
                for piece in &worn {
                    let pair = [piece.0, piece.1];
                    (c.add)(pair.as_ptr(), ids[0], 0, 0);
                }
            }
            for id in &ids[1..] {
                (c.clear)(*id);
            }
            let base_now = items_of(ids[0]);
            for piece in worn.iter().filter(|p| !base_now.contains(p)) {
                let pair = [piece.0, piece.1];
                (c.add)(pair.as_ptr(), over, 0, 0);
            }
        }
        if MERGES_SAID.fetch_add(1, Relaxed) < 120 {
            say(format_args!(
                "{} wears: {what} state {new:#x} locked to picked look (wardrobe OFF, game+{:#x})",
                lead.name,
                ret.wrapping_sub(BASE.load(Relaxed) as u64)
            ));
        }
        break;
    }
}

unsafe extern "C" fn state_put_on(regs: *mut Regs) {
    let regs = unsafe { &*regs };
    if regs.rcx < 0x1_0000 {
        return;
    }
    let Some(lead) = mem::u64(regs.rcx as usize + 0x20).and_then(lead_of_record) else {
        return;
    };
    game_view_pending(lead, regs.rdx as u32);
    let _ = FROM_STATE_SAID.fetch_add(1, Relaxed);
}

fn game_view_pending(lead: &Lead, handle: u32) {
    let base = COMPOSED_FROM
        .lock()
        .ok()
        .and_then(|mut from| from.iter().position(|f| f.0 == handle).map(|i| from.remove(i).1));
    if let Ok(mut pending) = PENDING_BODY.lock() {
        pending[lead.index] = base;
    }
}

fn game_view_at_dress(lead: &Lead, appearance: u64) {
    if IN_TICK.load(Relaxed) || appearance == lead.look.load(Relaxed) as u64 {
        return;
    }
    let composed = mem::u8(appearance as usize + 8).is_some_and(|k| k & 0xf == 3);
    let pieces = if composed { look_pieces(appearance) } else { None };
    let pending = PENDING_BODY.lock().ok().and_then(|mut p| p[lead.index].take());
    let Ok(mut view) = GAME_VIEW.lock() else { return };
    let body = pending.or_else(|| view[lead.index].as_ref().map(|v| v.0.clone()));
    view[lead.index] = match (pieces, body) {
        (Some(pieces), Some(body)) => {
            let flagged: Pieces = pieces.iter().filter(|p| body.contains(p)).copied().collect();
            let clothes: Pieces = pieces.iter().filter(|p| !body.contains(p)).copied().collect();
            if VIEW_SAID.fetch_add(1, Relaxed) < 40 {
                say(format_args!(
                    "{}: game dress view tracked ({} body, {} clothes)",
                    lead.name,
                    flagged.len(),
                    clothes.len()
                ));
            }
            guard_check(lead.index, &clothes);
            Some((flagged, clothes))
        }
        _ => None,
    };
}

// ---- Body: theirs & Moves (Protagonist Swap 2.1) ----

const RECORD_IDENTITY: usize = 0x174;
const RECORD_BRAWL: usize = 0x25c;
const LEAD_IDENTITY: [u32; 2] = [0xd058_819f, 0x072b_3ff4];
const LENT_FOR: std::time::Duration = std::time::Duration::from_secs(60 * 60 * 24 * 365);

struct Lent {
    record: usize,
    identity: u32,
    brawl: u32,
    extra: Vec<(usize, u32)>,
    when: std::time::Instant,
}

fn give_back_words(l: &Lent) -> bool {
    let mut done = mem::write_u32(l.record + RECORD_IDENTITY, l.identity)
        && mem::write_u32(l.record + RECORD_BRAWL, l.brawl);
    for (off, v) in &l.extra {
        done &= mem::write_u32(l.record + off, *v);
    }
    done
}

static LENT: Mutex<[Option<Lent>; 2]> = Mutex::new([None, None]);

fn body_lend(lead: &Lead) {
    let (own, other) = (lead.record.load(Relaxed), lead.other_record.load(Relaxed));
    if own < 0x1_0000 || other < 0x1_0000 || own == other {
        return;
    }
    let Ok(mut lent) = LENT.lock() else { return };
    if let Some(l) = lent[lead.index].take() {
        give_back_words(&l);
    }
    let (Some(own_identity), Some(own_brawl)) =
        (mem::u32(own + RECORD_IDENTITY), mem::u32(own + RECORD_BRAWL))
    else {
        return;
    };
    let kept = lent[1 - lead.index]
        .as_ref()
        .filter(|l| l.record == other)
        .map(|l| (l.identity, l.brawl));
    let Some((their_identity, their_brawl)) = kept.or_else(|| {
        Some((
            mem::u32(other + RECORD_IDENTITY)?,
            mem::u32(other + RECORD_BRAWL)?,
        ))
    }) else {
        return;
    };
    if own_identity != LEAD_IDENTITY[lead.index] {
        return;
    }
    let (brawl, whose) = match settings::moves(lead.index) {
        1 => match Some(LEADS[1 - lead.index].record.load(Relaxed))
            .filter(|r| *r >= 0x1_0000)
            .and_then(|r| mem::u32(r + RECORD_BRAWL))
        {
            Some(b) => (b, "the other lead's"),
            None => (own_brawl, "the lead's own"),
        },
        2 => (their_brawl, "the character's own"),
        _ => (own_brawl, "the lead's own"),
    };
    let done = mem::write_u32(other + RECORD_IDENTITY, own_identity)
        && mem::write_u32(other + RECORD_BRAWL, brawl);
    let other_kept: Vec<(usize, u32)> = lent[1 - lead.index]
        .as_ref()
        .filter(|l| l.record == other)
        .map(|l| l.extra.clone())
        .unwrap_or_default();
    let mut extra = Vec::new();
    for off in settings::lend_extra() {
        if off == RECORD_IDENTITY || off == RECORD_BRAWL || off >= 0x2a0 || off % 4 != 0 {
            continue;
        }
        let Some(mine) = mem::u32(own + off) else { continue };
        let theirs = other_kept
            .iter()
            .find(|e| e.0 == off)
            .map(|e| e.1)
            .or_else(|| mem::u32(other + off));
        let Some(theirs) = theirs else { continue };
        if mem::write_u32(other + off, mine) {
            extra.push((off, theirs));
        }
    }
    say(format_args!(
        "{}: body: theirs: lent identity {own_identity:08x}, moves {brawl:08x} ({whose}), {} extra words: {}",
        lead.name,
        extra.len(),
        if done { "ok" } else { "failed" }
    ));
    lent[lead.index] = Some(Lent {
        record: other,
        identity: their_identity,
        brawl: their_brawl,
        extra,
        when: std::time::Instant::now(),
    });
}

/// Restores words lent to a character's record when due (or immediately when `only_due == false`).
pub fn body_give_back(lead: Option<usize>, only_due: bool) {
    let Ok(mut lent) = LENT.lock() else { return };
    for (index, slot) in lent.iter_mut().enumerate() {
        if lead.is_some_and(|l| l != index)
            || !slot.as_ref().is_some_and(|l| !only_due || l.when.elapsed() >= LENT_FOR)
        {
            continue;
        }
        if let Some(l) = slot.take() {
            let done = give_back_words(&l);
            say(format_args!(
                "{}: body: theirs: restored character identity {:08x}, moves {:08x} and {} extra words{}",
                LEADS[index].name,
                l.identity,
                l.brawl,
                l.extra.len(),
                if done { "" } else { " (write failed)" }
            ));
        }
    }
}

static OWN_MOVES: Mutex<[Option<u32>; 2]> = Mutex::new([None, None]);

fn own_moves(lead: &Lead, active: bool) {
    let own = lead.record.load(Relaxed);
    if own < 0x1_0000 {
        return;
    }
    let Ok(mut kept) = OWN_MOVES.lock() else { return };
    let original = |i: usize, kept: &[Option<u32>; 2]| -> Option<u32> {
        kept[i].or_else(|| {
            Some(LEADS[i].record.load(Relaxed))
                .filter(|r| *r >= 0x1_0000)
                .and_then(|r| mem::u32(r + RECORD_BRAWL))
        })
    };
    let Some(mine) = original(lead.index, &kept) else { return };
    let want = if !active {
        mine
    } else {
        match settings::moves(lead.index) {
            1 => original(1 - lead.index, &kept).unwrap_or(mine),
            2 => Some(lead.other_record.load(Relaxed))
                .filter(|r| *r >= 0x1_0000 && settings::character(lead.index).key != 0)
                .and_then(|r| mem::u32(r + RECORD_BRAWL))
                .unwrap_or(mine),
            _ => mine,
        }
    };
    if want == mine {
        if kept[lead.index].take().is_some() {
            mem::write_u32(own + RECORD_BRAWL, mine);
            say(format_args!("{}: moves: restored own brawling style", lead.name));
        }
        return;
    }
    kept[lead.index] = Some(mine);
    if mem::write_u32(own + RECORD_BRAWL, want) {
        say(format_args!(
            "{}: moves: {want:08x} on own body (was {mine:08x})",
            lead.name
        ));
    }
}

// ---- Instant wardrobe & per-character wardrobe profiles (Protagonist Swap 2.5) ----

struct Guard {
    id: u32,
    name: u32,
    clothes: Pieces,
    until: std::time::Instant,
    tries: u8,
    due: bool,
}
static GUARD: Mutex<[Option<Guard>; 2]> = Mutex::new([None, None]);
const GUARD_FOR: std::time::Duration = std::time::Duration::from_secs(6);
const GUARD_TRIES: u8 = 3;

fn same_clothes(a: &[(u32, u32)], b: &[(u32, u32)]) -> bool {
    a.len() == b.len() && a.iter().all(|p| b.contains(p))
}

fn guard_check(index: usize, clothes: &[(u32, u32)]) {
    let Ok(mut g) = GUARD.lock() else { return };
    let Some(guard) = g[index].as_mut() else { return };
    if std::time::Instant::now() > guard.until {
        g[index] = None;
        return;
    }
    if !same_clothes(clothes, &guard.clothes) {
        say(format_args!(
            "guard: {}: game put other clothes ({} pcs) instead of restored {} pcs: re-dressing from registry",
            LEADS[index].name,
            clothes.len(),
            guard.clothes.len()
        ));
        guard.due = true;
    }
}

fn guard_tick() {
    let Ok(mut g) = GUARD.lock() else { return };
    for (i, slot) in g.iter_mut().enumerate() {
        let Some(guard) = slot.as_mut() else { continue };
        if std::time::Instant::now() > guard.until {
            *slot = None;
            continue;
        }
        if guard.due {
            guard.due = false;
            if guard.tries >= GUARD_TRIES {
                *slot = None;
                continue;
            }
            guard.tries += 1;
            crate::registry::dress_from_registry(guard.id, guard.name);
            say(format_args!(
                "guard: {}: dressed from registry again (try {})",
                LEADS[i].name, guard.tries
            ));
        }
    }
}

static PRESETS: Mutex<[Option<Vec<crate::profile::PresetNote>>; 2]> = Mutex::new([None, None]);
static PRESETS_DUE: AtomicBool = AtomicBool::new(true);
static PRESETS_STEADY: AtomicU64 = AtomicU64::new(0);
const PRESETS_SETTLE: std::time::Duration = std::time::Duration::from_secs(2);
static PRESETS_READY_SINCE: Mutex<Option<std::time::Instant>> = Mutex::new(None);
static EMPTIED: Mutex<Vec<(u32, Vec<u32>, std::time::Instant)>> = Mutex::new(Vec::new());

fn presets_tick() {
    if !PRESETS_DUE.load(Relaxed) {
        return;
    }
    let ready = local_player() != 0
        && crate::registry::LEAD_IDS
            .iter()
            .all(|id| crate::registry::slots(*id).is_some_and(|(_, s)| !s.is_empty()));
    if !ready {
        PRESETS_STEADY.store(0, Relaxed);
        return;
    }
    let first = PRESETS_STEADY.fetch_add(1, Relaxed) == 0;
    if let Ok(mut since) = PRESETS_READY_SINCE.lock() {
        if first || since.is_none() {
            *since = Some(std::time::Instant::now());
        }
        if since.is_some_and(|s| s.elapsed() >= PRESETS_SETTLE) {
            *since = None;
            drop(since);
            note_presets();
        }
    }
}

fn outgoing_slots(index: usize) -> Option<([u32; 2], Vec<crate::registry::SlotState>)> {
    if settings::profiles() == settings::Profiles::Off || local_player() == 0 {
        return None;
    }
    crate::registry::slots(crate::registry::LEAD_IDS[index])
}

fn note_presets() {
    let mut notes: [Option<Vec<crate::profile::PresetNote>>; 2] = [None, None];
    let mut all_slots: Vec<crate::registry::SlotState> = Vec::new();
    for (i, id) in crate::registry::LEAD_IDS.iter().enumerate() {
        let Some((_, slots)) = crate::registry::slots(*id) else { return };
        if slots.is_empty() {
            return;
        }
        all_slots.extend(slots.iter().cloned());
        notes[i] = Some(
            slots
                .iter()
                .map(|s| crate::profile::PresetNote {
                    name: s.name,
                    flag: crate::registry::name_flag(s.name),
                    a: s.a,
                    b: s.b,
                    pieces: s.pieces.as_ref().map_or(0, Vec::len),
                })
                .collect(),
        );
    }
    PRESETS_DUE.store(false, Relaxed);
    let fp = crate::profile::fingerprint(
        all_slots
            .iter()
            .map(|s| (s.name, s.a, s.b, s.pieces.as_deref().unwrap_or_default())),
    );
    crate::profile::set_fingerprint(fp);
    say(format_args!("profile: session registry fingerprint {fp:016x}"));
    if let Ok(mut p) = PRESETS.lock() {
        *p = notes;
    }
}

fn emptied_check() {
    let due: Vec<(u32, Vec<u32>, std::time::Instant)> = match EMPTIED.lock() {
        Ok(mut e) if !e.is_empty() => {
            let (due, keep): (Vec<_>, Vec<_>) = e
                .drain(..)
                .partition(|x| x.2.elapsed() >= std::time::Duration::from_secs(1));
            *e = keep;
            due
        }
        _ => return,
    };
    for (id, names, _) in due {
        let Some((_, slots)) = crate::registry::slots(id) else { continue };
        for name in names {
            if slots
                .iter()
                .find(|s| s.name == name)
                .is_none_or(|s| s.pieces.as_ref().is_none_or(Vec::is_empty))
            {
                say(format_args!("profile: slot {name:08x} emptied by the game"));
            }
        }
    }
}

fn character_id(lead: usize, key: u64) -> &'static str {
    let list = settings::roster(lead);
    if key == 0 {
        return list[0].id;
    }
    list.iter().find(|c| c.key == key).map_or("unknown", |c| c.id)
}

impl Lead {
    fn reset_session(&self, at_switch: bool) {
        if self.wearing() {
            ask_files(self.number.load(Relaxed) as u32, self.files_look());
            if !at_switch {
                say(format_args!("{} wears: a session starts: the look's files are asked for", self.name));
            }
        } else if settings::swapped(self.index) && !settings::restore() && self.known() && self.own_look.load(Relaxed) != 0 {
            ask_files(self.number.load(Relaxed) as u32, self.own_look.load(Relaxed));
            if !at_switch {
                say(format_args!("{} is themselves again: a session starts: their own look's files are asked for", self.name));
            }
        }
        self.loaded.store(false, Relaxed);
        if !at_switch {
            self.skin_made.store(false, Relaxed);
            self.skin_stale.store(true, Relaxed);
            self.merge_stale.store(true, Relaxed);
            self.merge_current.store(0, Relaxed);
            if let Ok(mut c) = self.chosen.lock() {
                c.clear();
            }
            if let Ok(mut t) = self.swapped_at.lock() {
                *t = None;
            }
            if let Ok(mut s) = self.swapped_peds.lock() {
                s.clear();
            }
            if let Ok(mut p) = self.pending_built_orig.lock() {
                *p = None;
            }
            if let Ok(mut r) = self.restore_retry.lock() {
                r.clear();
            }
            if let Ok(mut lp) = self.live_peds.lock() {
                lp.clear();
            }
            if let Ok(mut dr) = self.dress_retry.lock() {
                *dr = None;
            }
        }
        self.stand_in_asked.store(false, Relaxed);
        self.body_asked.store(false, Relaxed);
        if self.body_theirs() {
            self.body_files();
        }
        if self.played() {
            self.stand_in_files();
        }
        if at_switch {
            if let Ok(mut view) = GAME_VIEW.lock() {
                view[self.index] = None;
            }
            if let Ok(mut pending) = PENDING_BODY.lock() {
                pending[self.index] = None;
            }
            clear_kept_state(self.index);
            if let Ok(mut last) = WEARS_LAST.lock() {
                *last = None;
            }
        }
    }

    fn picked_pieces(&self, to: u64) -> Pieces {
        if to == 0 {
            let own = self.own_look.load(Relaxed) as u64;
            return if own == 0 { Vec::new() } else { look_pieces(own).unwrap_or_default() };
        }
        self.wearing_pieces.lock().map(|p| p.clone()).unwrap_or_default()
    }

    /// Instant wardrobe & per-character wardrobe profiles right after switching character.
    fn switched(
        &self,
        from: u64,
        to: u64,
        outgoing: Option<([u32; 2], Vec<crate::registry::SlotState>)>,
        dressed: bool,
    ) {
        use crate::profile::{self, Profile, SavedSlot, SlotNow, ARMOUR_SLOT, BASE_NAME, SAVED_TAG, TRANSIENT_SLOT};
        use crate::registry;
        use settings::{Instant, Profiles};
        let (instant, profiles) = (settings::instant(), settings::profiles());
        let lead_id = settings::roster(self.index)[0].id;
        let (from_id, to_id) = (character_id(self.index, from), character_id(self.index, to));
        let head = format!("instant: {lead_id} -> {to_id} (from {from_id})");
        if instant == Instant::Off && profiles == Profiles::Off {
            return;
        }
        let mut parts: Vec<String> = Vec::new();
        let mut captured = false;
        if profiles != Profiles::Off {
            if let Some((current_before, slots_before)) = &outgoing {
                let mut p = Profile {
                    lead: lead_id.into(),
                    character: from_id.into(),
                    current: *current_before,
                    ..Profile::default()
                };
                for s in slots_before {
                    let is_current = current_before.contains(&s.name);
                    let saved = s.a == SAVED_TAG && registry::name_flag(s.name) == 0;
                    if s.name != BASE_NAME && !is_current && !saved {
                        continue;
                    }
                    let mut pieces = s.pieces.clone().unwrap_or_default();
                    if is_current {
                        pieces = profile::without_slot(&pieces, TRANSIENT_SLOT, registry::slot_of);
                    }
                    p.put(SavedSlot { name: s.name, a: s.a, b: s.b, pieces });
                }
                say(format_args!(
                    "profile: {lead_id}-{from_id} kept: BASE {} pcs, current {:08x}/{:08x}, {} saved",
                    p.base().map_or(0, |b| b.pieces.len()),
                    p.current[0],
                    p.current[1],
                    p.saved().count()
                ));
                profile::remember(p);
                captured = true;
            }
        }
        if !dressed {
            return;
        }
        if instant.resets() {
            self.reset_session(true);
            parts.push("reset".into());
        }
        let id = registry::LEAD_IDS[self.index];
        if local_player() == 0 || registry::record(id).is_none() {
            return;
        }
        if instant.stores() && PRESETS_DUE.load(Relaxed) {
            note_presets();
        }
        if instant.stores() && PRESETS_DUE.load(Relaxed) {
            return;
        }
        let Some((current_now, slots_now)) = registry::slots(id) else { return };
        let presets: Vec<profile::PresetNote> = PRESETS.lock().ok().and_then(|p| p[self.index].clone()).unwrap_or_default();
        let preset = |name: u32| presets.iter().find(|p| p.name == name).copied();
        let now_of = |name: u32| -> SlotNow {
            let s = registry::slots(id).and_then(|(_, s)| s.into_iter().find(|s| s.name == name));
            SlotNow {
                flag: registry::name_flag(name),
                a: s.as_ref().map_or(0, |s| s.a),
                b: s.as_ref().map_or(0, |s| s.b),
                pieces: s.as_ref().and_then(|s| s.pieces.as_ref()).map_or(0, Vec::len),
            }
        };
        let outgoing_current: Pieces = match &outgoing {
            Some((c, s)) => s.iter().find(|x| x.name == c[0]).and_then(|x| x.pieces.clone()).unwrap_or_default(),
            None => slots_now.iter().find(|s| s.name == current_now[0]).and_then(|s| s.pieces.clone()).unwrap_or_default(),
        };
        if !instant.stores() {
            return;
        }
        let mut incoming = if profiles == Profiles::On && captured {
            profile::recall(lead_id, to_id)
        } else {
            None
        };
        let allowed = |name: u32, current: &[u32], a_after: u32| -> bool {
            profile::may_write(name, current, &now_of(name), a_after, preset(name).as_ref()).is_ok()
        };
        let mut given_back: Vec<u32> = Vec::new();
        let mut look_dress = true;
        let mut guard_clothes: Option<(u32, Pieces)> = None;
        if let Some(p) = incoming.clone() {
            let mut undo: Vec<registry::SlotState> = Vec::new();
            let mut failed = false;
            for s in p.saved() {
                if !allowed(s.name, &[], SAVED_TAG) {
                    failed = true;
                    break;
                }
                let before = slots_now
                    .iter()
                    .find(|x| x.name == s.name)
                    .cloned()
                    .unwrap_or(registry::SlotState { name: s.name, a: 0, b: 0, pieces: None });
                let r = if s.pieces.is_empty() {
                    registry::clear(id, s.name)
                } else {
                    registry::store(id, s.name, &s.pieces)
                };
                match r {
                    Ok(()) => {
                        registry::set_ab(id, s.name, s.a, s.b);
                        undo.push(before);
                        given_back.push(s.name);
                    }
                    Err(_) => {
                        failed = true;
                        break;
                    }
                }
            }
            if failed {
                for s in undo.iter().rev() {
                    let r = match s.pieces.as_ref().filter(|x| !x.is_empty()) {
                        Some(x) => registry::store(id, s.name, x),
                        None => registry::clear(id, s.name),
                    };
                    if r.is_ok() {
                        registry::set_ab(id, s.name, s.a, s.b);
                    }
                }
                given_back.clear();
                incoming = None;
            } else {
                for s in slots_now
                    .iter()
                    .filter(|s| s.a == SAVED_TAG && s.name != BASE_NAME && !given_back.contains(&s.name))
                {
                    if allowed(s.name, &[], 0) {
                        let _ = registry::clear(id, s.name);
                    }
                }
            }
        }
        if let Some(p) = &incoming {
            if registry::name_flag(current_now[0]) == 0 && registry::name_flag(p.current[0]) == 0 {
                let target = p.current[0];
                if let Some(cs) = p.slot(target) {
                    let is_saved = cs.a == SAVED_TAG;
                    let clothes = if is_saved {
                        cs.pieces.clone()
                    } else {
                        profile::carry_slot(&outgoing_current, &cs.pieces, ARMOUR_SLOT, registry::slot_of)
                    };
                    if !given_back.contains(&target) && allowed(target, &[current_now[0]], now_of(target).a) {
                        if registry::store(id, target, &clothes).is_ok() {
                            given_back.push(target);
                            guard_clothes = Some((target, clothes));
                        }
                    }
                }
                for which in 0..2 {
                    if registry::name_flag(p.current[which]) == 0 {
                        registry::set_current(id, p.current[which], which as u32);
                    }
                }
            }
            if let Some(b) = p.base().filter(|b| !b.pieces.is_empty()) {
                if registry::store(id, BASE_NAME, &b.pieces).is_ok() {
                    given_back.push(BASE_NAME);
                }
            }
            look_dress = !settings::profile_dress_registry();
            parts.push("profile restored".into());
        } else {
            let picked = self.picked_pieces(to);
            if !picked.is_empty() {
                let split = profile::split(&picked, registry::body_flag);
                if split.usable() {
                    let _ = registry::store(id, BASE_NAME, &split.body);
                    let cur = current_now[0];
                    let clothes = profile::carry_slot(&outgoing_current, &split.clothes, ARMOUR_SLOT, registry::slot_of);
                    if allowed(cur, &[cur], now_of(cur).a) {
                        let _ = registry::store(id, cur, &clothes);
                    }
                    parts.push(format!("BASE {} + cur {}", split.body.len(), clothes.len()));
                } else {
                    let _ = registry::store(id, BASE_NAME, &picked);
                    parts.push(format!("BASE fallback {}", picked.len()));
                }
            }
        }
        registry::tell_base(id);
        say(format_args!("{head}: {}", parts.join(" | ")));
        if incoming.is_some() {
            if look_dress {
                let look = if to == 0 { self.own_look.load(Relaxed) } else { self.look.load(Relaxed) };
                if look != 0 {
                    self.dress_player(look, "the look after profile restore");
                }
            } else {
                let name = registry::slots(id).map_or(current_now[0], |(c, _)| c[0]);
                registry::dress_from_registry(id, name);
                if let Some((_, clothes)) = guard_clothes.take() {
                    if let Ok(mut g) = GUARD.lock() {
                        g[self.index] = Some(Guard {
                            id,
                            name,
                            clothes,
                            until: std::time::Instant::now() + GUARD_FOR,
                            tries: 0,
                            due: false,
                        });
                    }
                }
            }
            if let Ok(mut e) = EMPTIED.lock() {
                e.push((id, given_back, std::time::Instant::now()));
            }
        }
    }
}

/// Places the hooks, all at once with the game's other threads held.
pub fn install(base: usize) -> Result<(), String> {
    BASE.store(base, Relaxed);
    crate::registry::set_base(base);
    crate::watch::set_base(base);
    let mut patches: Vec<Patch> = vec![
        hook::hook_entry(base + APPLY_OUTFIT, &APPLY_OUTFIT_PROLOGUE, outfit_entered, "dress hook")?,
        hook::hook_entry(base + BUILD_PED, &BUILD_PED_PROLOGUE, build_entered, "build hook")?,
        // The call site is checked against the routine's address, so it is made before the
        // entry above is written (the call's bytes do not change).
        hook::redirect_call(base + WRAPPER_DRESS_SITE, base + APPLY_OUTFIT, dress_called, true, "repeat filter")?,
        hook::hook_entry(base + CREATE_PLAYER, &CREATE_PLAYER_PROLOGUE, create_entered, "session hook")?,
        hook::redirect_call(base + EVERY_FRAME_SITE, base + EVERY_FRAME_TARGET, tick, false, "every-frame hook")?,
    ];
    for (rva, prologue, cb, label) in [
        (ADD_PIECE, ADD_PIECE_PROLOGUE.as_slice(), piece_added as hook::Before, "add-piece guard"),
        (FINISH_STATE, FINISH_STATE_PROLOGUE.as_slice(), state_finished as hook::Before, "finish-state"),
        (MERGE_STATES, FINISH_STATE_PROLOGUE.as_slice(), states_merged as hook::Before, "merge-states"),
        (FROM_STATE, FROM_STATE_PROLOGUE.as_slice(), state_put_on as hook::Before, "dress-from-state"),
    ] {
        match hook::hook_entry(base + rva, prologue, cb, label) {
            Ok(patch) => patches.push(patch),
            Err(why) => say(format_args!("optional hook {label} skipped: {why}")),
        }
    }
    hook::write_live(&patches)?;
    say(format_args!("{} hooks placed (core + composer state hooks)", patches.len()));
    Ok(())
}

/// PR #40: checks that all 5 core hook sites in this mapped image accept `VirtualProtect`
/// (`PAGE_EXECUTE_READWRITE` or `PAGE_EXECUTE_WRITECOPY`), so duplicate read-only file mappings
/// under VODKA/Darner are skipped cleanly.
pub fn hooks_writable(base: usize) -> bool {
    use windows_sys::Win32::System::Memory::{
        PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, VirtualProtect,
    };
    let sites = [
        (APPLY_OUTFIT, APPLY_OUTFIT_PROLOGUE.len()),
        (BUILD_PED, BUILD_PED_PROLOGUE.len()),
        (CREATE_PLAYER, CREATE_PLAYER_PROLOGUE.len()),
        (WRAPPER_DRESS_SITE, 5),
        (EVERY_FRAME_SITE, 5),
    ];
    for (rva, len) in sites {
        let addr = (base + rva) as *const core::ffi::c_void;
        let mut old = 0u32;
        let ok = unsafe {
            VirtualProtect(addr, len, PAGE_EXECUTE_READWRITE, &mut old) != 0
                || VirtualProtect(addr, len, PAGE_EXECUTE_WRITECOPY, &mut old) != 0
        };
        if !ok {
            return false;
        }
        unsafe {
            VirtualProtect(addr, len, old, &mut old);
        }
    }
    true
}

/// Whether the bytes at every hook's place are ready (either clean stock bytes or already hooked
/// by another compatible mod such as `bbc_mods.dll` that we can chain onto cleanly).
pub fn code_ready(base: usize) -> bool {
    let check = |rva: usize, bytes: &[u8]| {
        let len = bytes.len().max(14);
        let mut b = vec![0u8; len];
        mem::bytes(base + rva, &mut b) && hook::is_entry_or_hook(&b, bytes)
    };
    let call = |site: usize, target: usize| {
        let mut b = [0u8; 5];
        mem::bytes(base + site, &mut b) && hook::is_call_or_hook(&b, base + site, base + target)
    };
    check(APPLY_OUTFIT, &APPLY_OUTFIT_PROLOGUE)
        && check(BUILD_PED, &BUILD_PED_PROLOGUE)
        && check(CREATE_PLAYER, &CREATE_PLAYER_PROLOGUE)
        && call(WRAPPER_DRESS_SITE, APPLY_OUTFIT)
        && call(EVERY_FRAME_SITE, EVERY_FRAME_TARGET)
}
