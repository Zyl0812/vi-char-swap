//! The characters' pictures for the menu. They are read while the game runs, from the player's own
//! copy of the game (`ttdb`) or from pictures the player puts beside the DLL: the mod carries no
//! picture, only the number each one has in the game's file. Who has none shows initials.
//!
//! Everything happens on one thread of its own, started when the menu is first opened: the game
//! has its files open by then, and ours is open only for the moment the packed data takes to read.
//! The unpacking runs at the lowest priority, and only that (`quietly`): with every core busy such
//! a thread may stand still for seconds, so it must hold nothing then that another thread waits
//! for, like the log, the process's memory or Windows' list of DLLs. The menu never waits: `get` gives what is there so far. Each picture is
//! kept in the three sizes the menu draws, 36 KB in all, with its ground behind it: under 3 MB for
//! the game's, 11 MB if every character had one.
//!
//! Nothing here may panic (the release build ends the whole game on one). A picture that cannot be
//! read is left out, and the log says why, once for each reason.

use std::ffi::{c_void, OsString};
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::{Acquire, Relaxed, Release}};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HMODULE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, MODULEENTRY32W, TH32CS_SNAPMODULE,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_sys::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST, THREAD_PRIORITY_NORMAL};

use crate::roster::ALL;
use crate::ttdb::{self, buffer, SIDE};

/// The game's picture file, from the game's folder.
const FILE: &str = r"data\ttdb\ui\ttdb_ui.ttpf";
/// The folder for the player's own pictures, beside the DLL: `<character id>.png` or `.jpg`.
pub const FOLDER: &str = "protagonist-swap-pictures";
/// The largest file taken from it, and the sides a picture may have.
const MOST_BYTES: u64 = 8 * 1024 * 1024;
const SIDES: std::ops::RangeInclusive<u32> = 16..=4096;

/// The sizes the menu draws: in the grid, on a lead's card, in the picker's bottom panel.
pub const SIZES: [i32; 3] = [62, 56, 44];

/// The finished head portraits (cut out, 128 x 128): the number each has in the game's file. A
/// contact record of the game's holds it beside a hash of the character's name, which is how
/// these were tied (2026-12-20): by the character's id, unless said otherwise. The leads' records
/// (player_lucia, player_jason) hold numbers that the game's own table of other names turns into
/// these two.
#[rustfmt::skip]
const PORTRAITS: &[(&str, u64)] = &[
    ("lucia", 0xa27b_0ebc_09c9_2015),
    ("jason", 0xbdf6_b744_566d_3c62),
    ("abe_gonzales", 0x4fed_3574_84f6_33ca),
    ("andrea", 0xfc2d_2497_66a9_62e1),
    ("andres_deleon", 0x3746_2d58_d36c_9c53),
    ("andy", 0x94e7_c018_4fcb_12cb),
    ("annabelle", 0x3008_9c9b_4092_081a),
    ("billy", 0x4f19_1347_d9ef_7dde),
    ("brian", 0x4d57_0338_6b98_03a5),
    ("donnie", 0x24b4_cf94_2674_3bb0),
    ("drequan", 0x6ba1_614d_0940_fa25),
    ("dunk", 0x10a1_1762_aac8_f9c9),
    ("evelyn_andrews", 0x3798_9b91_1b6a_79f5),
    ("felipe", 0xa948_86c3_40c3_34c2),
    ("karim", 0xa17c_b1b8_74a0_09d3),
    ("kat", 0x775d_6c73_0a81_cf52),
    ("linda", 0x8329_42ae_c1c0_625a),
    // INFERRED: the record is named "mia_caminos", while the roster's id is only "mia" (its model
    // is cs_mia_caminos, see tools\gen-roster.ps1). Nobody has compared the two in the game.
    ("mia", 0xdbd3_4d10_7bb9_f53e),
    ("nicole", 0xd7df_9941_912a_1b0b),
    ("papa_audacity", 0xe90e_ae2b_c0d6_6649),
    ("raul", 0x5ff4_9f24_a633_cdae),
    ("tyrone_russo", 0xaebf_4ee4_2a16_33ff),
    ("valentina", 0x7e08_4c61_37ba_78cf),
    ("vicki", 0x305a_412d_c7cd_485a),
    ("yago_jimenez", 0xbe6c_e82e_ed7c_96b5),
    ("yasmani_cabrera", 0xc69e_1996_2b16_6bda),
    ("yolanda", 0x8150_d9d4_fe3f_937a),
    // Tied by the first name alone, which only one character of the roster has: less certain.
    ("giorgio_gallo", 0x215a_4d8f_ffc3_d047),
    ("kenton_rees", 0xb21e_55d4_7298_a8f8),
    ("nate_bozer", 0x87e6_33fd_c4c3_2b70),
    ("randy_kozlov", 0xb5d9_bc4d_c435_1020),
];

/// For those without a portrait, the round picture their contact has on the phone, where it shows
/// the person (some are drawn faces). Tied the same way. Left out: logos (Bailey, Jeff, Noah,
/// Rosebud), the tractor and the Santiago picture (the game gives either to two characters of the
/// roster, and which of them it shows is not settled), the shared grey silhouette, and Kordell's,
/// which is not fit for a menu.
/// Off in alpha 2.4: only the real portraits are shown, initials for everyone else.
const PHONE_PICTURES: bool = false;
#[rustfmt::skip]
const AVATARS: &[(&str, u64)] = &[
    ("baelux", 0x199c_0ad1_0143_a49d),
    ("benedict_halifax", 0xedef_6d4d_c4db_917c),
    ("benicio_banda", 0xe9fe_854a_71e5_44d8),
    ("boobie", 0xe02f_129f_c333_e4e6),
    ("cal", 0x68af_708b_0c05_b5fa),
    ("carter_abbott", 0x6317_4530_035d_8e6d),
    ("cecilia_richardson", 0xb78e_2251_5d30_4986),
    ("cesar_navarro", 0xc19c_356a_95cf_b8ec),
    ("chester", 0xeeea_feae_da76_1883),
    ("danny", 0x0d99_3ce6_8188_a297),
    ("dardan", 0xbe2e_3934_82f6_b86c),
    ("dook", 0x0668_7937_d59c_28cf),
    ("dorean", 0x03bb_3d70_d9d7_c346),
    ("dwnply", 0x3073_4042_3310_cf4a),
    ("emilio_rayos", 0xfc82_b7a1_70f5_ecc7),
    ("francisco_delgado", 0x346b_25e0_545a_543f),
    ("gustavo_herrera", 0x4bea_ef34_34a3_ba4d),
    ("jalen_wang", 0x8354_75d2_46c0_d639),
    ("joey", 0x13e8_6f77_8f0c_87f4),
    ("judd_beavan", 0xb1ad_48ce_4ddd_808e),
    ("levi", 0xd5d1_4631_0be1_155c),
    // Its record is named "lori_heder", as her model is (cs_lori_heder, tools\gen-roster.ps1).
    ("lori", 0x9e6b_c0cb_62e9_b4a1),
    ("lorena_caminos", 0x8bef_bf9a_d7fe_5a5f),
    ("mandy", 0x7027_4b59_cd28_5231),
    ("manuel", 0x6d1b_0d9b_66c4_9943),
    ("marta_ruiz", 0x431b_6166_c322_b9c2),
    ("mattia", 0xa626_b444_5a94_76a5),
    ("parole_officer", 0xc1dc_dee5_d65e_9389),
    ("petra_navarro", 0x7e4b_e3d6_b27f_0811),
    ("pilot_pete", 0x4395_6d19_fb2e_feb9),
    ("ricky_miller", 0x278b_fe2b_39d5_fd95),
    ("roxy", 0x4299_3e67_b094_4ae1),
    ("runthagauntlet", 0xd4b5_d5c1_9bc4_46f0),
    ("santino", 0x6a59_47f1_f51d_2737),
    ("scarlet_sun", 0xe29f_e0c5_ddee_185a),
    ("selina", 0x1c90_20f3_b258_bc94),
    ("shanese", 0xfec0_fead_1223_c282),
    ("sparky", 0x1eff_1a13_033a_39be),
    ("wade_howard", 0x2d4d_d4a2_2983_6b61),
    ("wyman", 0x91ec_1e01_a708_6cdd),
    ("yvonne", 0x4ea0_5805_74d3_9c00),
    ("zach", 0x4a8e_76c1_7338_cf83),
    // By the first name alone, as above.
    ("raina_koleva", 0xc26c_b441_803a_60e1),
    ("vinny_capsik", 0xaae0_f496_7225_2fdd),
];

/// The ground behind a portrait, which is cut out: the mock-up's colours, its own for those it
/// shows, and one of them for everyone else.
const GROUNDS: [(&str, [u8; 3]); 10] = [
    ("vicki", [0x6D, 0x35, 0x57]),
    ("mandy", [0x31, 0x5A, 0x6B]),
    ("baelux", [0x6B, 0x4A, 0x25]),
    ("roxy", [0x5A, 0x2C, 0x3C]),
    ("mia", [0x3D, 0x4F, 0x7A]),
    ("kat", [0x2F, 0x62, 0x54]),
    ("raul", [0x4C, 0x5A, 0x2E]),
    ("cal", [0x6D, 0x4A, 0x2A]),
    ("jason", [0x31, 0x46, 0x5F]),
    ("lucia", [0x7A, 0x3B, 0x2C]),
];

fn ground(id: &str) -> [u8; 3] {
    let any = id.bytes().fold(7usize, |h, b| h.wrapping_mul(31).wrapping_add(usize::from(b))) % GROUNDS.len();
    GROUNDS.iter().find(|g| g.0 == id).or(GROUNDS.get(any)).map_or([0x2C, 0x2C, 0x30], |g| g.1)
}

/// A finished picture: for each of `SIZES` its pixels row by row, as 0x00RRGGBB.
pub struct Pic([Vec<u32>; 3]);

impl Pic {
    /// The room for one, to be filled by `shrink`. None: no memory for it.
    fn empty() -> Option<Pic> {
        let [a, b, c] = SIZES.map(|size| buffer((size * size) as usize, 0u32));
        Some(Pic([a?, b?, c?]))
    }

    /// The pixels for one of `SIZES` (none for another size).
    pub fn pixels(&self, size: i32) -> Option<&[u32]> {
        SIZES.iter().zip(&self.0).find(|s| *s.0 == size).map(|s| s.1.as_slice())
    }
}

/// A place for everyone: the roster's characters in its order, then the two leads. A picture is
/// put in once and stays, so the menu reads it without a lock.
const PLACES: usize = ALL.len() + 2;
static PICS: [OnceLock<Pic>; PLACES] = [const { OnceLock::new() }; PLACES];
/// Who has a picture, or will once it is ready: known before the first one is, for the order of
/// the grid. `ORDER` goes up when this changes, `READY` with each picture.
static HAS: [AtomicBool; PLACES] = [const { AtomicBool::new(false) }; PLACES];
static ORDER: AtomicUsize = AtomicUsize::new(0);
static READY: AtomicUsize = AtomicUsize::new(0);

/// The ids in the order of the places.
fn ids() -> impl Iterator<Item = &'static str> {
    ALL.iter().map(|c| c.0).chain(["lucia", "jason"])
}

/// The place of a character's picture, from their id.
pub fn place(id: &str) -> Option<usize> {
    ids().position(|c| c == id)
}

pub fn get(place: usize) -> Option<&'static Pic> {
    PICS.get(place)?.get()
}

/// For each place, whether there is a picture or will be.
pub fn all_that_have() -> Vec<bool> {
    HAS.iter().map(|h| h.load(Acquire)).collect()
}

/// A number that changes when the answer of `all_that_have` does.
pub fn order() -> usize {
    ORDER.load(Acquire)
}

/// How many pictures there are so far.
pub fn ready() -> usize {
    READY.load(Acquire)
}

/// Runs `work` on this thread at the lowest priority. `work` only counts: it must not log, take or
/// give back memory, open files or load DLLs, as each of those holds a lock the game waits for too.
fn quietly<T>(work: impl FnOnce() -> T) -> T {
    // SAFETY: this thread's own priority.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST) };
    let done = work();
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL) };
    done
}

/// Starts the loading, the first time only. From the menu's thread, when the menu is opened.
pub fn start() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Relaxed) {
        return;
    }
    let work = || {
        let folder = crate::SELF_PATH.get().map(|p| p.with_file_name(FOLDER));
        for line in load(folder.as_deref(), places()).lines {
            crate::log(&line);
        }
    };
    if std::thread::Builder::new().name("protagonist-swap pictures".into()).spawn(work).is_err() {
        crate::log("pictures: their thread could not be started: the menu shows initials");
    }
}

/// What the loading came to.
pub struct Report {
    /// For the log: one line for the whole, one for each kind of failure.
    pub lines: Vec<String>,
    #[cfg_attr(not(test), allow(dead_code))]
    pub from_game: usize,
    #[cfg_attr(not(test), allow(dead_code))]
    pub own: usize,
}

/// Why pictures were left out: each reason with how many, and the names of the first few.
#[derive(Default)]
struct Failures(Vec<(&'static str, usize, String)>);

impl Failures {
    fn add(&mut self, why: &'static str, who: &str) {
        match self.0.iter_mut().find(|f| f.0 == why) {
            Some(f) => {
                f.1 += 1;
                if f.1 <= 5 {
                    f.2 = format!("{}, {who}", f.2);
                }
            }
            None => self.0.push((why, 1, who.to_string())),
        }
    }
}

/// Reads all pictures there are, the game's first. `places`: where the game may be, asked for one
/// by one until the file is found.
pub fn load(folder: Option<&Path>, places: impl Iterator<Item = (&'static str, PathBuf)>) -> Report {
    let began = Instant::now();
    let mut failed = Failures::default();
    let mut own = folder.map(|f| own_files(f, &mut failed)).unwrap_or_default();

    let wanted: Vec<(&str, u64, bool)> =
        PORTRAITS.iter().map(|p| (p.0, p.1, true)).chain(AVATARS.iter().filter(|_| PHONE_PICTURES).map(|a| (a.0, a.1, false))).collect();
    let keys: Vec<u64> = wanted.iter().map(|w| w.1).collect();
    let found = find(places);
    let mut packed: Vec<(usize, &str, bool, Vec<u8>)> = Vec::new();
    let file_text = match &found {
        None => "the game's picture file was not found (a line game_dir = the game's folder in protagonist-swap.ini tells the mod where it is)".to_string(),
        Some((how, path)) => {
            // Shared in every way: whoever opens the file while we have it is not held up.
            let opened = std::fs::OpenOptions::new().read(true).share_mode(7).open(path);
            let data = opened.map_err(|_| ttdb::Bad::Read).and_then(|mut f| ttdb::read(&mut f, &keys));
            match data {
                Err(bad) => format!("the game's picture file {} (by {how}) is not used: {}", path.display(), bad.why()),
                Ok(data) => {
                    for ((id, _, portrait), data) in wanted.iter().zip(data) {
                        match (place(id), data) {
                            (Some(at), Ok(data)) => packed.push((at, id, *portrait, data)),
                            (_, Err(bad)) => failed.add(bad.why(), id),
                            (None, _) => {}
                        }
                    }
                    format!("the game's picture file found by {how}: {}", path.display())
                }
            }
        }
    };

    // Who will have one: said at once, so that the grid's order is settled before the pictures
    // come in one after another.
    let expected: Vec<usize> = packed.iter().map(|p| p.0).chain(own.iter().map(|o| o.0)).collect();
    tell(&expected);
    let (mut from_game, mut by_hand) = (0, 0);
    // One room for all of the game's pictures.
    let mut room = ttdb::Room::new();
    let mut game_picture = |at: usize, failed: &mut Failures| {
        let Some((_, id, portrait, data)) = packed.iter().find(|p| p.0 == at) else { return };
        // An avatar is a round picture already: cut a little closer, so that its own edge is gone.
        let cut = if *portrait { 0 } else { 2 };
        let made = match (&mut room, Pic::empty()) {
            (Some(room), Some(mut pic)) => quietly(|| {
                let px = ttdb::unpack(data, room)?;
                shrink(px, cut, ground(id), &mut pic).ok_or(ttdb::Bad::Damaged)
            })
            .map(|()| pic),
            _ => Err(ttdb::Bad::Memory),
        };
        match made {
            Ok(pic) => from_game += usize::from(put(at, pic)),
            Err(bad) => failed.add(bad.why(), id),
        }
    };
    for (at, ..) in packed.iter().filter(|p| !own.iter().any(|o| o.0 == p.0)) {
        game_picture(*at, &mut failed);
    }
    if !own.is_empty() {
        let gdi = GdiPlus::start();
        for (at, id, path) in own.drain(..) {
            // GDI+ takes memory and may load DLLs as it reads, so this is not for `quietly`: it
            // rests after each picture instead, as long as that one took.
            let one = Instant::now();
            let read = match &gdi {
                Some(g) => g.picture(&path),
                None => Err("not shown: Windows' GDI+ is missing"),
            };
            std::thread::sleep(one.elapsed().min(Duration::from_millis(50)));
            let made = read.and_then(|px| {
                let mut pic = Pic::empty().ok_or(ttdb::Bad::Memory.why())?;
                quietly(|| shrink(&px, 1, ground(id), &mut pic)).ok_or(ttdb::Bad::Damaged.why())?;
                Ok(pic)
            });
            match made {
                Ok(pic) => by_hand += usize::from(put(at, pic)),
                Err(why) => {
                    failed.add(why, &path.file_name().unwrap_or_default().to_string_lossy());
                    game_picture(at, &mut failed);
                }
            }
        }
    }
    if expected.iter().any(|at| get(*at).is_none()) {
        tell(&expected.into_iter().filter(|at| get(*at).is_some()).collect::<Vec<_>>());
    }

    let mut lines = vec![format!(
        "pictures: {from_game} of {} from the game and {by_hand} from {FOLDER}, in {} ms; {file_text}; everyone else shows initials",
        wanted.len(),
        began.elapsed().as_millis()
    )];
    lines.extend(failed.0.iter().map(|(why, n, who)| format!("pictures: {n} {why}: {who}{}", if *n > 5 { ", ..." } else { "" })));
    Report { lines, from_game, own: by_hand }
}

/// Says who has a picture or will have one.
fn tell(who: &[usize]) {
    for (at, has) in HAS.iter().enumerate() {
        has.store(who.contains(&at), Release);
    }
    ORDER.fetch_add(1, Release);
}

fn put(at: usize, pic: Pic) -> bool {
    let new = PICS.get(at).is_some_and(|p| p.set(pic).is_ok());
    READY.fetch_add(usize::from(new), Release);
    new
}

/// A square picture of `SIDE` made into the menu's sizes, on its ground: each pixel is the mean of
/// those it covers. `cut`: pixels left off at each edge. None: `px` is too small.
fn shrink(px: &[[u8; 4]], cut: usize, ground: [u8; 3], pic: &mut Pic) -> Option<()> {
    for (to, size) in pic.0.iter_mut().zip(SIZES) {
        let n = size.max(1) as usize;
        let step = (SIDE - 2 * cut.min(SIDE / 4)) as f32 / n as f32;
        // The pixels a place covers along one side, with how much of each.
        let covered = |i: usize| {
            let (from, to) = (cut as f32 + i as f32 * step, cut as f32 + (i + 1) as f32 * step);
            (from as usize..(to.ceil() as usize).min(SIDE)).map(move |p| (p, (to.min(p as f32 + 1.0) - from.max(p as f32)).max(0.0)))
        };
        for (i, o) in to.iter_mut().enumerate() {
            let (mut sum, mut solid, mut all) = ([0f32; 3], 0f32, 0f32);
            for (y, down) in covered(i / n) {
                for (x, across) in covered(i % n) {
                    let p = px.get(y * SIDE + x)?;
                    let share = down * across;
                    let part = share * f32::from(p[3]) / 255.0;
                    all += share;
                    solid += part;
                    sum.iter_mut().zip(p).for_each(|(s, c)| *s += part * f32::from(*c));
                }
            }
            let all = all.max(f32::EPSILON);
            *o = sum.iter().zip(ground).fold(0, |v, (s, g)| {
                let c = (s + (all - solid) * f32::from(g)) / all;
                v << 8 | (c + 0.5).clamp(0.0, 255.0) as u32
            });
        }
    }
    Some(())
}

// Where the game is.

/// The folders to look in, with how each was come by, in order. The modules are only listed if it
/// comes to them: Windows holds up whoever loads a DLL or starts a thread meanwhile.
fn places() -> impl Iterator<Item = (&'static str, PathBuf)> {
    let mut out = Vec::new();
    let mut add = |how, path: Option<OsString>| out.extend(path.filter(|p| !p.is_empty()).map(|p| (how, PathBuf::from(p))));
    // VODKA and CNF are told by this one, Darner by the other, or by its command line
    // (darner.exe run "...\game_scarlett_master.exe").
    add("LARP_GAME_DIR", std::env::var_os("LARP_GAME_DIR"));
    add("game_dir in protagonist-swap.ini", Some(crate::settings::game_dir().into()));
    add("DARNER_GAME_DIR", std::env::var_os("DARNER_GAME_DIR"));
    for arg in std::env::args_os().skip(1).take(64).filter(|a| a.to_string_lossy().contains(['\\', '/'])) {
        add("the command line", Some(arg));
    }
    add("the runtime's folder", std::env::current_exe().ok().map(Into::into));
    add("the working folder", std::env::current_dir().ok().map(Into::into));
    out.into_iter().chain(std::iter::once_with(modules).flatten().map(|m| ("a module of the game", m)))
}

/// The files of the modules loaded in this process, without Windows' own.
fn modules() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let windows = std::env::var("SystemRoot").unwrap_or_default().to_lowercase();
    // SAFETY: a snapshot of our own process, read with a record of the size it asks for.
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, GetCurrentProcessId());
        if all == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut m: MODULEENTRY32W = std::mem::zeroed();
        m.dwSize = size_of::<MODULEENTRY32W>() as u32;
        let mut more = Module32FirstW(all, &mut m);
        while more != 0 && out.len() < 1000 {
            let name = m.szExePath.split(|c| *c == 0).next().unwrap_or_default();
            let path = PathBuf::from(String::from_utf16_lossy(name));
            let of_windows = !windows.is_empty() && path.to_string_lossy().to_lowercase().starts_with(&windows);
            if !of_windows && !out.iter().any(|p| p.parent() == path.parent()) {
                out.push(path);
            }
            more = Module32NextW(all, &mut m);
        }
        CloseHandle(all);
    }
    out
}

/// The game's picture file: at or above the first of the places that has it, three folders up at
/// most.
fn find(mut places: impl Iterator<Item = (&'static str, PathBuf)>) -> Option<(&'static str, PathBuf)> {
    places.find_map(|(how, path)| Some((how, path.ancestors().take(4).map(|p| p.join(FILE)).find(|f| f.is_file())?)))
}

// The player's own pictures.

/// The pictures in the player's folder: whose, and the file. A PNG goes before a JPG.
fn own_files(folder: &Path, failed: &mut Failures) -> Vec<(usize, &'static str, PathBuf)> {
    let mut out: Vec<(usize, &'static str, PathBuf)> = Vec::new();
    let Ok(dir) = std::fs::read_dir(folder) else { return out };
    for entry in dir.take(5000) {
        // Not passed over: on a disk with errors the same one may come again for ever.
        let Ok(path) = entry.map(|e| e.path()) else {
            failed.add("could not be listed to the end", FOLDER);
            break;
        };
        let part = |p: Option<&std::ffi::OsStr>| p.unwrap_or_default().to_string_lossy().to_lowercase();
        let (stem, kind) = (part(path.file_stem()), part(path.extension()));
        if !matches!(kind.as_str(), "png" | "jpg" | "jpeg") {
            continue;
        }
        let Some((at, id)) = ids().enumerate().find(|i| i.1 == stem) else {
            failed.add("not named after a character's id", &path.file_name().unwrap_or_default().to_string_lossy());
            continue;
        };
        match out.iter_mut().find(|o| o.0 == at) {
            Some(o) if kind == "png" => o.2 = path,
            Some(_) => {}
            None => out.push((at, id, path)),
        }
    }
    out
}

/// A PNG's or JPG's width and height, from its own header: told before anything is decoded, so
/// that a small file that unpacks into gigabytes is never begun. None: neither of the two.
fn sides(b: &[u8]) -> Option<(u32, u32)> {
    let two = |at: usize| Some(u32::from(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?)));
    if b.starts_with(b"\x89PNG\r\n\x1A\n") && b.get(12..16) == Some(b"IHDR") {
        let four = |at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?));
        return Some((four(16)?, four(20)?));
    }
    if !b.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut at = 2;
    loop {
        // A marker, filled up with FFs at will; then (but for a few) its length and its data.
        if *b.get(at)? != 0xFF {
            return None;
        }
        match *b.get(at + 1)? {
            0xFF => at += 1,
            0x01 | 0xD0..=0xD7 => at += 2,
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => return Some((two(at + 7)?, two(at + 5)?)),
            0xD9 | 0xDA => return None,
            _ => at += 2 + two(at + 2)? as usize,
        }
    }
}

type Handle = *mut c_void;
type Status = i32;

#[repr(C)]
struct StartupInput {
    version: u32,
    debug: usize,
    no_thread: i32,
    no_codecs: i32,
}

/// Windows' own reader of PNG and JPG, GDI+. Looked up when first needed and not imported: as
/// winmm.dll the mod is loaded with the runtime itself, which must start whether it is there or not.
struct GdiPlus {
    token: usize,
    shutdown: unsafe extern "system" fn(usize),
    stream: unsafe extern "system" fn(*const u8, u32) -> Handle,
    from_stream: unsafe extern "system" fn(Handle, *mut Handle) -> Status,
    from_pixels: unsafe extern "system" fn(i32, i32, i32, i32, *mut u8, *mut Handle) -> Status,
    dispose: unsafe extern "system" fn(Handle) -> Status,
    width: unsafe extern "system" fn(Handle, *mut u32) -> Status,
    height: unsafe extern "system" fn(Handle, *mut u32) -> Status,
    graphics: unsafe extern "system" fn(Handle, *mut Handle) -> Status,
    end_graphics: unsafe extern "system" fn(Handle) -> Status,
    interpolation: unsafe extern "system" fn(Handle, i32) -> Status,
    offset: unsafe extern "system" fn(Handle, i32) -> Status,
    #[allow(clippy::type_complexity)]
    draw: unsafe extern "system" fn(Handle, Handle, i32, i32, i32, i32, i32, i32, i32, i32, i32, *const c_void, *const c_void, *const c_void) -> Status,
}

unsafe fn system_dll(name: &str) -> Option<HMODULE> {
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let dll = unsafe { LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    (!dll.is_null()).then_some(dll)
}

/// A function of a loaded DLL as the type `F`, which must be a function pointer.
unsafe fn function<F>(dll: HMODULE, name: &std::ffi::CStr) -> Option<F> {
    let f = unsafe { GetProcAddress(dll, name.as_ptr().cast()) }?;
    // SAFETY: both are pointers to a function; the caller names the function's real type.
    Some(unsafe { std::mem::transmute_copy(&f) })
}

impl GdiPlus {
    fn start() -> Option<GdiPlus> {
        // SAFETY: the types are those of Windows' headers (gdiplusflat.h, shlwapi.h).
        unsafe {
            let (gdi, shell) = (system_dll("gdiplus.dll")?, system_dll("shlwapi.dll")?);
            let startup: unsafe extern "system" fn(*mut usize, *const StartupInput, *mut c_void) -> Status = function(gdi, c"GdiplusStartup")?;
            let mut this = GdiPlus {
                token: 0,
                shutdown: function(gdi, c"GdiplusShutdown")?,
                stream: function(shell, c"SHCreateMemStream")?,
                from_stream: function(gdi, c"GdipCreateBitmapFromStream")?,
                from_pixels: function(gdi, c"GdipCreateBitmapFromScan0")?,
                dispose: function(gdi, c"GdipDisposeImage")?,
                width: function(gdi, c"GdipGetImageWidth")?,
                height: function(gdi, c"GdipGetImageHeight")?,
                graphics: function(gdi, c"GdipGetImageGraphicsContext")?,
                end_graphics: function(gdi, c"GdipDeleteGraphics")?,
                interpolation: function(gdi, c"GdipSetInterpolationMode")?,
                offset: function(gdi, c"GdipSetPixelOffsetMode")?,
                draw: function(gdi, c"GdipDrawImageRectRectI")?,
            };
            let input = StartupInput { version: 1, debug: 0, no_thread: 0, no_codecs: 0 };
            let mut token = 0;
            if startup(&mut token, &input, std::ptr::null_mut()) != 0 {
                // Not started: nothing to shut down.
                std::mem::forget(this);
                return None;
            }
            this.token = token;
            Some(this)
        }
    }

    /// The middle square of a picture file, `SIDE` pixels wide, as `ttdb::unpack` gives them. From
    /// a tall picture a square nearer its top, where the head is.
    fn picture(&self, path: &Path) -> Result<Vec<[u8; 4]>, &'static str> {
        const UNREADABLE: &str = "could not be opened";
        const BROKEN: &str = "not a PNG or JPG that Windows can read";
        const NO_MEMORY: &str = "not enough memory";
        let file = std::fs::File::open(path).map_err(|_| UNREADABLE)?;
        let size = file.metadata().map_err(|_| UNREADABLE)?.len();
        if size > MOST_BYTES {
            return Err("larger than 8 MB");
        }
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(size as usize + 1).map_err(|_| NO_MEMORY)?;
        file.take(MOST_BYTES).read_to_end(&mut bytes).map_err(|_| UNREADABLE)?;
        let (width, height) = sides(&bytes).ok_or(BROKEN)?;
        if !SIDES.contains(&width) || !SIDES.contains(&height) {
            return Err("smaller than 16 or larger than 4096 pixels a side");
        }
        let mut out = buffer(SIDE * SIDE, [0u8; 4]).ok_or(NO_MEMORY)?;
        // SAFETY: GDI+'s calls on objects made here and let go of here. `out` is `SIDE` rows of
        // `SIDE` pixels of four bytes, as told, and outlives the bitmap drawn on.
        let drawn = unsafe {
            let stream = (self.stream)(bytes.as_ptr(), bytes.len() as u32);
            if stream.is_null() {
                return Err(NO_MEMORY);
            }
            let (mut from, mut to, mut pen): (Handle, Handle, Handle) = (std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
            let (mut w, mut h) = (0, 0);
            const N: i32 = SIDE as i32;
            // 0x26200A: 32 bits a pixel with alpha; in memory blue, green, red, alpha.
            let ok = (self.from_stream)(stream, &mut from) == 0
                && !from.is_null()
                && (self.width)(from, &mut w) == 0
                && (self.height)(from, &mut h) == 0
                && (w, h) == (width, height)
                && (self.from_pixels)(N, N, N * 4, 0x26_200A, out.as_mut_ptr().cast(), &mut to) == 0
                && !to.is_null()
                && (self.graphics)(to, &mut pen) == 0
                && !pen.is_null()
                // The best scaling, and pixels counted from their corners.
                && (self.interpolation)(pen, 7) == 0
                && (self.offset)(pen, 4) == 0
                && {
                    let side = w.min(h) as i32;
                    let (x, y) = ((w as i32 - side) / 2, (h as i32 - side) / 4);
                    (self.draw)(pen, from, 0, 0, N, N, x, y, side, side, 2, std::ptr::null(), std::ptr::null(), std::ptr::null()) == 0
                };
            if !pen.is_null() {
                (self.end_graphics)(pen);
            }
            for image in [to, from].into_iter().filter(|i| !i.is_null()) {
                (self.dispose)(image);
            }
            // IUnknown's third function, Release.
            let table = *(stream as *const *const unsafe extern "system" fn(Handle) -> u32);
            (*table.add(2))(stream);
            ok
        };
        // GDI+ takes a file that was cut off and leaves clear what is missing.
        if !drawn || out.iter().all(|p| p[3] == 0) {
            return Err(BROKEN);
        }
        out.iter_mut().for_each(|p| p.swap(0, 2));
        Ok(out)
    }
}

impl Drop for GdiPlus {
    fn drop(&mut self) {
        // SAFETY: started once, and every object of it is gone.
        unsafe { (self.shutdown)(self.token) };
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn every_number_belongs_to_one_character() {
        let all: Vec<_> = PORTRAITS.iter().chain(AVATARS).collect();
        for (i, (id, key)) in all.iter().enumerate() {
            assert!(place(id).is_some(), "{id} is not in the roster");
            assert!(all[..i].iter().all(|o| o.0 != *id && o.1 != *key), "{id} twice");
        }
        assert_eq!((PORTRAITS.len(), AVATARS.len()), (31, 44));
    }

    #[test]
    fn a_picture_is_put_on_its_ground() {
        // Left half red, right half clear.
        let px: Vec<[u8; 4]> = (0..SIDE * SIDE).map(|i| if i % SIDE < SIDE / 2 { [255, 0, 0, 255] } else { [9, 9, 9, 0] }).collect();
        let mut pic = Pic::empty().unwrap();
        shrink(&px, 0, [0x10, 0x20, 0x30], &mut pic).unwrap();
        for size in SIZES {
            let p = pic.pixels(size).unwrap();
            let n = size as usize;
            assert_eq!(p.len(), n * n);
            assert_eq!((p[0], p[n - 1]), (0xFF0000, 0x102030));
        }
        assert!(pic.pixels(61).is_none());
        assert!(shrink(&px[..100], 0, [0; 3], &mut pic).is_none());
    }

    #[test]
    fn sides_from_the_header() {
        let mut png = b"\x89PNG\r\n\x1A\n\0\0\0\x0DIHDR".to_vec();
        png.extend([0, 0, 1, 0, 0, 0, 2, 0]);
        assert_eq!(sides(&png), Some((256, 512)));
        let jpg = [0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 1, 2, 0xFF, 0xFF, 0xC2, 0, 17, 8, 1, 0, 2, 0];
        assert_eq!(sides(&jpg), Some((512, 256)));
        for b in [&png[..], &jpg[..]] {
            for end in 0..b.len() {
                assert_eq!(sides(&b[..end]), None);
            }
        }
        assert_eq!(sides(b"BM and then something"), None);
        assert_eq!(sides(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0, 0, 0, 0, 0]), None);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pswap-test-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn own_pictures_good_and_bad() {
        let dir = scratch("own");
        let png = |side: usize, colour: [u8; 4]| crate::shots::png(&vec![colour; side * side], side);
        let write = |name: &str, data: &[u8]| std::fs::write(dir.join(name), data).unwrap();
        write("abel.png", &png(200, [0, 200, 0, 255]));
        write("ABEL.jpg", b"the PNG goes first");
        write("ali.png", b"not a picture at all");
        write("alicia.png", &png(8, [1, 2, 3, 255]));
        write("alex.jpg", &png(64, [9, 9, 200, 255])); // a PNG by another name is fine
        write("nobody.png", b"");
        write("notes.txt", b"");
        let cut = png(300, [5, 5, 5, 255]);
        write("andy.png", &cut[..60]);
        write("bert.png", &vec![0; MOST_BYTES as usize + 1]);
        let mut vast = png(16, [0; 4]);
        vast[16..24].copy_from_slice(&[0, 0, 0xFF, 0xFF, 0, 0, 0xFF, 0xFF]);
        write("bones.png", &vast);

        let report = load(Some(&dir), std::iter::empty());
        std::fs::remove_dir_all(&dir).unwrap();
        println!("{}", report.lines.join("\n"));
        assert_eq!((report.own, report.from_game), (2, 0));
        let colour = |id: &str| get(place(id).unwrap()).map(|p| p.pixels(62).unwrap()[62 * 31 + 31]);
        assert_eq!(colour("abel"), Some(0x00C800));
        assert_eq!(colour("alex"), Some(0x0909C8));
        for id in ["ali", "alicia", "andy", "bert", "bones"] {
            assert_eq!(colour(id), None);
            assert!(!all_that_have()[place(id).unwrap()]);
        }
        assert!(all_that_have()[place("abel").unwrap()]);
        // The whole, then a line for each of: not a picture (3), too small or too large (2), too
        // many bytes, not a character.
        assert_eq!(report.lines.len(), 5);
    }

    #[test]
    fn the_file_is_found_above_a_program_in_the_game_folder() {
        let dir = scratch("find");
        let file = dir.join(FILE);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"").unwrap();
        // The first that has it ends the search: what comes after is not even asked for.
        let more = std::iter::once_with(|| panic!("asked for more places than needed"));
        let found = find([("a", dir.join("no").join("such")), ("b", dir.join("game.exe"))].into_iter().chain(more));
        let none = find([("c", PathBuf::from("Z:\\nowhere\\at\\all"))].into_iter());
        // What VODKA says goes before everything else that is looked at.
        std::env::set_var("LARP_GAME_DIR", &dir);
        let first = find(super::places());
        std::env::remove_var("LARP_GAME_DIR");
        assert!(super::places().any(|p| p.0 == "the runtime's folder"));
        assert!(super::places().any(|p| p.0 == "a module of the game"));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(first, Some(("LARP_GAME_DIR", file.clone())));
        assert_eq!(found, Some(("a", file)));
        assert_eq!(none, None);
    }

    /// The real file, read only: PSWAP_TEST_GAME_DIR is the game's folder.
    #[test]
    #[ignore = "needs PSWAP_TEST_GAME_DIR"]
    fn the_games_own_file() {
        let game = PathBuf::from(std::env::var_os("PSWAP_TEST_GAME_DIR").unwrap());
        let began = Instant::now();
        let keys: Vec<u64> = PORTRAITS.iter().chain(AVATARS).map(|p| p.1).collect();
        let mut f = std::fs::File::open(game.join(FILE)).unwrap();
        let data = ttdb::read(&mut f, &keys).unwrap();
        println!("read in {:?}", began.elapsed());
        let mut room = ttdb::Room::new().unwrap();
        for ((id, _), d) in PORTRAITS.iter().chain(AVATARS).zip(&data) {
            let px = ttdb::unpack(d.as_ref().unwrap_or_else(|e| panic!("{id}: {e:?}")), &mut room).unwrap();
            assert!(px.iter().any(|p| p[3] > 250), "{id} is empty");
            if let Some(to) = std::env::var_os("PSWAP_TEST_RAW_OUT") {
                std::fs::write(Path::new(&to).join(format!("{id}.rgba")), px.concat()).unwrap();
            }
        }
        println!("{} pictures in {:?} in all", data.len(), began.elapsed());
    }
}
