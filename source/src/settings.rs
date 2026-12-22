//! Mod settings: `protagonist-swap.ini` beside the DLL, reloaded every second while the game
//! runs and updated live from the localized F5 overlay menu. Supports all 313 story characters
//! for both Lucia and Jason, instant wardrobe, per-character wardrobe profiles, Body/Moves,
//! plus Mandy Love's `lucia_clothes` clothing merge and `=` naked toggle.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Wardrobe {
    Off,
    On,
    Auto,
}

/// Instant wardrobe: what the mod does to the game's outfit registry right after a character
/// switch in F5, so that the wardrobe, clothes shops and body armour work without a save and load.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Instant {
    Off,
    Store,
    Reset,
    On,
}

impl Instant {
    pub fn stores(self) -> bool {
        matches!(self, Instant::Store | Instant::On)
    }
    pub fn resets(self) -> bool {
        matches!(self, Instant::Reset | Instant::On)
    }
}

/// Wardrobe profiles per character: on (kept and restored on switch), capture (only written to
/// files, nothing restored) or off.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Profiles {
    Off,
    Capture,
    On,
}

/// A character a lead can wear the look of: id, display name, 64-bit model key, gender tag, and
/// verified outfit count.
pub struct Character {
    pub id: &'static str,
    pub name: &'static str,
    pub key: u64,
    /// `b'f'` female, `b'm'` male, `0` own lead.
    pub kind: u8,
    /// Verified count of own looks (`default_look`) in game build 1.0.2.1 (`0` for own lead).
    pub looks: u16,
}

/// The leads: 0 Lucia, 1 Jason.
pub const LEADS: usize = 2;

/// Main cast characters shown first and cycled with Left/Right on the main menu row.
const TESTED: [&[&str]; LEADS] = [
    &["mandy", "vicki", "baelux", "roxy"],
    &["cal", "boobie", "drequan", "raul", "brian"],
];
const OWN_KIND: [u8; LEADS] = [b'f', b'm'];

/// The leads' own models (`player_story000_00` and `_01`). Each lead is also offered the other lead.
pub const LEAD_KEYS: [u64; LEADS] = [0x6b13_b6b4_3f95_9856, 0xfbf1_dae4_1545_b75d];
static ROSTERS: [OnceLock<Vec<Character>>; LEADS] = [OnceLock::new(), OnceLock::new()];

/// Groups in the character picker.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Group {
    Own,
    Main,
    Same,
    Unknown,
    Other,
}

/// All known characters for a lead: lead herself/himself, main cast, cross-lead, then all 313
/// story characters grouped by gender.
pub fn roster(lead: usize) -> &'static [Character] {
    ROSTERS[lead].get_or_init(|| {
        let all = crate::roster::ALL;
        let make = |c: &(&'static str, &'static str, u64, u8, u16)| Character {
            id: c.0,
            name: c.1,
            key: c.2,
            kind: c.3,
            looks: c.4,
        };
        let mut list = vec![Character {
            id: ["lucia", "jason"][lead],
            name: ["露西娅（原主角）", "杰森（原主角）"][lead],
            key: 0,
            kind: 0,
            looks: 0,
        }];
        list.extend(
            TESTED[lead]
                .iter()
                .filter_map(|id| all.iter().find(|c| c.0 == *id))
                .map(make),
        );
        list.push(Character {
            id: ["jason", "lucia"][lead],
            name: ["Jason (杰森)", "Lucia (露西娅)"][lead],
            key: LEAD_KEYS[1 - lead],
            kind: OWN_KIND[1 - lead],
            looks: 0,
        });
        let rest = |kind: u8| all.iter().filter(move |c| c.3 == kind && !TESTED[lead].contains(&c.0));
        let other = if lead == 0 { b'm' } else { b'f' };
        list.extend(rest(OWN_KIND[lead]).map(make));
        list.extend(rest(b'?').map(make));
        list.extend(rest(other).map(make));
        list
    })
}

pub fn group(lead: usize, index: usize) -> Group {
    let list = roster(lead);
    let kind = list[index.min(list.len() - 1)].kind;
    if index == 0 {
        Group::Own
    } else if index <= TESTED[lead].len() + 1 {
        Group::Main
    } else if kind == OWN_KIND[lead] {
        Group::Same
    } else if kind == b'?' {
        Group::Unknown
    } else {
        Group::Other
    }
}

/// How many entries Left/Right cycles through on the main screen (own + main cast + other lead).
pub fn quick(lead: usize) -> usize {
    2 + TESTED[lead].len()
}

pub fn other_kind(lead: usize, index: usize) -> bool {
    let list = roster(lead);
    let kind = list[index.min(list.len() - 1)].kind;
    index != 0 && kind != b'?' && kind != OWN_KIND[lead]
}

/// Recently picked characters (ids, newest first, up to 5 per lead).
static RECENT: Mutex<[Vec<&'static str>; LEADS]> = Mutex::new([Vec::new(), Vec::new()]);

/// Characters' own skeletons (experimental, off by default).
static OWN_BODY: AtomicBool = AtomicBool::new(false);
/// Moves per lead: 0 own, 1 other lead's, 2 character's own.
static MOVES: [AtomicU8; LEADS] = [AtomicU8::new(0), AtomicU8::new(0)];
/// Extra record offsets lent with `own_body` (from PSM test 28: cures the red health bar).
static LEND_EXTRA: Mutex<Vec<usize>> = Mutex::new(Vec::new());
const LEND_DEFAULT: [usize; 19] = [
    0x170, 0x17c, 0x1fc, 0x218, 0x228, 0x240, 0x244, 0x19c, 0x1c0, 0x1cc, 0x1d4, 0x1d8, 0x204,
    0x208, 0x234, 0x268, 0x26c, 0x288, 0x294,
];

/// Default menu key: F5 (`0x74`), configurable in the menu or INI.
static MENU_KEY: AtomicU16 = AtomicU16::new(0x74);
/// Whether the overlay menu is enabled.
static OVERLAY_ENABLED: AtomicBool = AtomicBool::new(true);
/// Optional game folder path (`game_dir = ...`) for reading portraits when auto-detection fails.
static GAME_DIR: Mutex<String> = Mutex::new(String::new());

/// Instant wardrobe: 3 = On (default).
static INSTANT: AtomicU8 = AtomicU8::new(3);
/// Per-character wardrobe profiles: 1 = Capture (default safe mode; switch to On in F5 menu).
static PROFILES: AtomicU8 = AtomicU8::new(1);
/// 1 = registry (default), 0 = look.
static PROFILE_DRESS: AtomicU8 = AtomicU8::new(1);

pub fn overlay_enabled() -> bool {
    OVERLAY_ENABLED.load(Relaxed)
}

pub fn set_overlay_enabled(on: bool) {
    let _held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    OVERLAY_ENABLED.store(on, Relaxed);
    save();
}

pub fn menu_key() -> u16 {
    MENU_KEY.load(Relaxed)
}

const KEY_NAMES: [(u16, &str); 13] = [
    (0x2D, "Insert"),
    (0x2E, "Delete"),
    (0x24, "Home"),
    (0x23, "End"),
    (0x21, "PageUp"),
    (0x22, "PageDown"),
    (0x13, "Pause"),
    (0x91, "ScrollLock"),
    (0x09, "Tab"),
    (0x08, "Backspace"),
    (0xC0, "Tilde"),
    (0x6A, "NumpadMultiply"),
    (0x6D, "NumpadMinus"),
];

pub fn key_name(k: u16) -> String {
    match k {
        0x70..=0x7B => format!("F{}", k - 0x6F),
        0x41..=0x5A | 0x30..=0x39 => (k as u8 as char).to_string(),
        0x60..=0x69 => format!("Numpad{}", k - 0x60),
        _ => KEY_NAMES
            .iter()
            .find(|n| n.0 == k)
            .map_or_else(|| format!("{k:#04x}"), |n| n.1.to_string()),
    }
}

pub fn menu_key_name() -> String {
    key_name(menu_key())
}

pub fn key_allowed(k: u16) -> bool {
    (0x08..=0xFE).contains(&k)
        && !matches!(k, 0x0D | 0x1B | 0x25..=0x28 | 0x10..=0x12 | 0xA0..=0xA5 | 0x5B | 0x5C)
}

pub fn game_dir() -> String {
    GAME_DIR.lock().map(|d| d.clone()).unwrap_or_default()
}

fn parse_menu_key(v: &str) -> Option<u16> {
    let v = v.trim();
    let k = if let Some(hex) = v.strip_prefix("0x").or_else(|| v.strip_prefix("0X")) {
        u16::from_str_radix(hex, 16).ok()?
    } else {
        (0x08..=0xFEu16).find(|k| key_name(*k).eq_ignore_ascii_case(v))?
    };
    key_allowed(k).then_some(k)
}

pub fn set_menu_key(k: u16) {
    if !key_allowed(k) {
        return;
    }
    let _held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    MENU_KEY.store(k, Relaxed);
    save();
}

pub fn own_body() -> bool {
    OWN_BODY.load(Relaxed)
}

pub fn set_own_body(on: bool) {
    let _held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    OWN_BODY.store(on, Relaxed);
    save();
}

/// Whether the lead is to be built from the character's own model: `own_body` is on and the
/// character is neither the lead themselves nor the other lead.
pub fn body_theirs(lead: usize) -> bool {
    let key = character(lead).key;
    own_body() && key != 0 && !LEAD_KEYS.contains(&key)
}

pub fn moves(lead: usize) -> u8 {
    MOVES[lead].load(Relaxed).min(2)
}

fn moves_text(lead: usize) -> &'static str {
    ["own", "other", "theirs"][moves(lead) as usize]
}

pub fn set_moves(lead: usize, moves: u8) {
    let _held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    MOVES[lead].store(moves.min(2), Relaxed);
    save();
}

pub fn lend_extra() -> Vec<usize> {
    let v = LEND_EXTRA.lock().map(|v| v.clone()).unwrap_or_default();
    if v.is_empty() {
        LEND_DEFAULT.to_vec()
    } else {
        v
    }
}

pub fn parse_instant(v: &str) -> Option<Instant> {
    match v.trim().to_ascii_lowercase().as_str() {
        "on" | "1" | "yes" => Some(Instant::On),
        "store" => Some(Instant::Store),
        "reset" => Some(Instant::Reset),
        "off" | "0" | "no" => Some(Instant::Off),
        _ => None,
    }
}

pub fn parse_profiles(v: &str) -> Option<Profiles> {
    match v.trim().to_ascii_lowercase().as_str() {
        "on" | "1" | "yes" => Some(Profiles::On),
        "capture" => Some(Profiles::Capture),
        "off" | "0" | "no" => Some(Profiles::Off),
        _ => None,
    }
}

pub fn instant() -> Instant {
    [Instant::Off, Instant::Store, Instant::Reset, Instant::On]
        [INSTANT.load(Relaxed).min(3) as usize]
}

pub fn profiles() -> Profiles {
    [Profiles::Off, Profiles::Capture, Profiles::On][PROFILES.load(Relaxed).min(2) as usize]
}

pub fn set_profiles(p: Profiles) {
    let _held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    PROFILES.store(
        match p {
            Profiles::Off => 0,
            Profiles::Capture => 1,
            Profiles::On => 2,
        },
        Relaxed,
    );
    save();
}

pub fn profile_dress_registry() -> bool {
    PROFILE_DRESS.load(Relaxed) == 1
}

fn instant_text() -> &'static str {
    ["off", "store", "reset", "on"][INSTANT.load(Relaxed).min(3) as usize]
}

fn profiles_text() -> &'static str {
    ["off", "capture", "on"][PROFILES.load(Relaxed).min(2) as usize]
}

fn profile_dress_text() -> &'static str {
    if profile_dress_registry() { "registry" } else { "look" }
}

pub fn recent(lead: usize) -> Vec<usize> {
    let ids = RECENT.lock().map(|r| r[lead].clone()).unwrap_or_default();
    ids.iter()
        .filter_map(|id| roster(lead).iter().position(|c| c.id == *id))
        .collect()
}

fn recent_text(lead: usize) -> String {
    RECENT.lock().map(|r| r[lead].join(", ")).unwrap_or_default()
}

/// Both leads start as themselves unless `protagonist-swap.ini` picks another character.
static CHARACTER: [AtomicUsize; LEADS] = [AtomicUsize::new(0), AtomicUsize::new(0)];
static LOOK: [AtomicUsize; LEADS] = [AtomicUsize::new(0), AtomicUsize::new(0)];
static WARDROBE: [AtomicU8; LEADS] = [AtomicU8::new(2), AtomicU8::new(1)];
static RESTORE: AtomicBool = AtomicBool::new(false);
static PLACES: AtomicBool = AtomicBool::new(true);
static LUCIA_CLOTHES: AtomicBool = AtomicBool::new(true);
static SWAPPED: [AtomicBool; LEADS] = [AtomicBool::new(false), AtomicBool::new(false)];
static FILE: Mutex<()> = Mutex::new(());

pub fn lucia_clothes() -> bool {
    LUCIA_CLOTHES.load(Relaxed)
}

pub fn character_index(lead: usize) -> usize {
    CHARACTER[lead].load(Relaxed).min(roster(lead).len() - 1)
}

pub fn character(lead: usize) -> &'static Character {
    &roster(lead)[character_index(lead)]
}

pub fn look(lead: usize) -> usize {
    LOOK[lead].load(Relaxed)
}

pub fn wardrobe(lead: usize) -> Wardrobe {
    match WARDROBE[lead].load(Relaxed) {
        1 => Wardrobe::On,
        2 => Wardrobe::Auto,
        _ => Wardrobe::Off,
    }
}

pub fn restore() -> bool {
    RESTORE.load(Relaxed)
}

pub fn swapped(lead: usize) -> bool {
    SWAPPED[lead].load(Relaxed)
}

pub fn swap_places() -> bool {
    PLACES.load(Relaxed)
}

const HEAD: &str = "\
; VI Character Swap 2.0 (全部 313 剧情角色 + 汉化 F5 头像网格菜单 + 即时衣橱 + 穿搭档案 + 独立骨架/动作)
; 在游戏中按 F5（或手柄 RB + 十字键右）打开/关闭菜单；菜单热键可在界面内自由修改。
; mod: on / off（卸载前请先设为 off，进游戏保存并读档一次，切换双主角各保存一次再删除文件）。
; lucia / jason: 角色 id（如 lucia、mandy、vicki、baelux、roxy、cal、raul...），lucia_look / jason_look 为预设服装编号。
; wardrobe / jason_wardrobe: on（允许衣橱/商店穿衣）或 off（固定使用上方预设服装编号）。
; lucia_clothes: on（允许同性别替换角色直接穿戴露西娅的存档/剧情/衣橱服装，需开启衣橱穿衣）。
; instant_wardrobe: on（换角后无需保存读档，衣橱/商店/防弹衣立即生效）。
; wardrobe_profiles: on（按角色独立保存并还原穿搭）/ capture（仅记录不覆写）/ off（关闭）。
; swap_places: on（防重影：遇到当前扮演的 NPC 本人时自动替换为主角，切换后双向实时还原）。
; lucia_moves / jason_moves: own / other / theirs（格斗动作风格，读档后生效）。
; own_body: off / on（实验性：使用角色自身骨架，停用衣橱，读档后生效）。
; game_dir: 可选，手动指定游戏目录以便读取角色头像（一般自动识别无需填写）。
";

pub fn file() -> Option<PathBuf> {
    crate::SELF_PATH.get().map(|p| p.with_file_name("protagonist-swap.ini"))
}

fn text_now() -> String {
    let head: String = HEAD.lines().map(|l| format!("{l}\r\n")).collect();
    let dir = game_dir();
    let dir_line = if dir.is_empty() {
        String::new()
    } else {
        format!("game_dir = {dir}\r\n")
    };
    format!(
        "{head}mod = {}\r\nlucia = {}\r\nlucia_look = {}\r\nwardrobe = {}\r\nlucia_clothes = {}\r\nlucia_moves = {}\r\njason = {}\r\njason_look = {}\r\njason_wardrobe = {}\r\njason_moves = {}\r\nswap_places = {}\r\ninstant_wardrobe = {}\r\nwardrobe_profiles = {}\r\nprofile_dress = {}\r\nown_body = {}\r\noverlay = {}\r\nmenu_key = {}\r\nlucia_recent = {}\r\njason_recent = {}\r\nlucia_was_swapped = {}\r\njason_was_swapped = {}\r\n{dir_line}",
        if restore() { "off" } else { "on" },
        character(0).id,
        look(0),
        if wardrobe(0) == Wardrobe::Off { "off" } else { "on" },
        if lucia_clothes() { "on" } else { "off" },
        moves_text(0),
        character(1).id,
        look(1),
        if wardrobe(1) == Wardrobe::Off { "off" } else { "on" },
        moves_text(1),
        if swap_places() { "on" } else { "off" },
        instant_text(),
        profiles_text(),
        profile_dress_text(),
        if own_body() { "on" } else { "off" },
        if overlay_enabled() { "on" } else { "off" },
        menu_key_name(),
        recent_text(0),
        recent_text(1),
        if swapped(0) { "yes" } else { "no" },
        if swapped(1) { "yes" } else { "no" },
    )
}

fn summary() -> String {
    format!(
        "settings: mod {}, Lucia as {} look {}, wardrobe {:?}, lucia_clothes {}, moves {}, Jason as {} look {}, wardrobe {:?}, moves {}, swap_places {}, instant {}, profiles {}, own_body {}",
        if restore() { "OFF" } else { "ON" },
        character(0).id,
        look(0),
        wardrobe(0),
        if lucia_clothes() { "ON" } else { "OFF" },
        moves_text(0),
        character(1).id,
        look(1),
        wardrobe(1),
        moves_text(1),
        if swap_places() { "ON" } else { "OFF" },
        instant_text(),
        profiles_text(),
        if own_body() { "ON" } else { "OFF" },
    )
}

/// Decodes UTF-8 (with optional BOM) or UTF-16LE/BE so Windows Notepad edits always parse cleanly.
fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = rest
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let u16s: Vec<u16> = rest
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8_lossy(body).into_owned()
}

pub fn reload() -> Option<String> {
    let _held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    let path = file()?;
    if !path.exists() {
        let _ = std::fs::write(&path, text_now());
    }
    let bytes = std::fs::read(&path).ok()?;
    let text = decode(&bytes);
    let before = summary();
    apply(&text);
    for lead in 0..LEADS {
        if character(lead).key != 0 && !SWAPPED[lead].swap(true, Relaxed) {
            save();
        }
    }
    let after = summary();
    (after != before).then_some(after)
}

fn apply(text: &str) {
    let parse_moves = |v: &str| match v {
        "other" => 1,
        "theirs" | "character" => 2,
        _ => 0,
    };
    for line in text.lines() {
        let line = line.split(';').next().unwrap_or("").trim();
        let Some((k, raw_v)) = line.split_once('=') else { continue };
        let k = k.trim().to_ascii_lowercase();
        let raw_v = raw_v.trim();
        let v = raw_v.to_ascii_lowercase();
        let number = v.parse::<usize>().ok().filter(|n| *n < 128);
        let named = |lead: usize| roster(lead).iter().position(|c| c.id == v);
        match k.as_str() {
            "mod" => RESTORE.store(matches!(v.as_str(), "off" | "0"), Relaxed),
            "wardrobe" | "lucia_wardrobe" => WARDROBE[0].store(
                match v.as_str() {
                    "on" | "1" | "auto" => 2,
                    _ => 0,
                },
                Relaxed,
            ),
            "lucia_clothes" => LUCIA_CLOTHES.store(!matches!(v.as_str(), "off" | "0"), Relaxed),
            "jason_wardrobe" => {
                WARDROBE[1].store(if matches!(v.as_str(), "off" | "0") { 0 } else { 1 }, Relaxed)
            }
            "lucia_moves" => MOVES[0].store(parse_moves(&v), Relaxed),
            "jason_moves" => MOVES[1].store(parse_moves(&v), Relaxed),
            "swap_places" => PLACES.store(matches!(v.as_str(), "on" | "1"), Relaxed),
            "own_body" => OWN_BODY.store(matches!(v.as_str(), "on" | "1" | "yes"), Relaxed),
            "lucia_body" | "jason_body" => {
                if v == "theirs" {
                    OWN_BODY.store(true, Relaxed);
                }
            }
            "instant_wardrobe" => {
                if let Some(m) = parse_instant(&v) {
                    INSTANT.store(m as u8, Relaxed);
                }
            }
            "wardrobe_profiles" => {
                if let Some(p) = parse_profiles(&v) {
                    PROFILES.store(p as u8, Relaxed);
                }
            }
            "profile_dress" => {
                PROFILE_DRESS.store(if v == "look" { 0 } else { 1 }, Relaxed);
            }
            "lend_extra" => {
                let offs: Vec<usize> = v
                    .split(',')
                    .filter_map(|s| {
                        let s = s.trim().trim_start_matches("0x").trim_start_matches("0X");
                        usize::from_str_radix(s, 16).ok()
                    })
                    .collect();
                if let Ok(mut e) = LEND_EXTRA.lock() {
                    *e = offs;
                }
            }
            "game_dir" => {
                if let Ok(mut d) = GAME_DIR.lock() {
                    *d = raw_v.trim_matches('"').to_string();
                }
            }
            "overlay" => OVERLAY_ENABLED.store(!matches!(v.as_str(), "off" | "0"), Relaxed),
            "menu_key" => {
                if let Some(key) = parse_menu_key(raw_v) {
                    MENU_KEY.store(key, Relaxed);
                }
            }
            "lucia_recent" | "jason_recent" => {
                let lead = usize::from(k == "jason_recent");
                let ids: Vec<&'static str> = v
                    .split(',')
                    .filter_map(|id| {
                        roster(lead)
                            .iter()
                            .find(|c| c.key != 0 && c.id == id.trim())
                            .map(|c| c.id)
                    })
                    .take(5)
                    .collect();
                if let Ok(mut r) = RECENT.lock() {
                    r[lead] = ids;
                }
            }
            "lucia_was_swapped" => {
                if matches!(v.as_str(), "yes" | "on" | "1") {
                    SWAPPED[0].store(true, Relaxed);
                }
            }
            "jason_was_swapped" => {
                if matches!(v.as_str(), "yes" | "on" | "1") {
                    SWAPPED[1].store(true, Relaxed);
                }
            }
            "look" | "lucia_look" => {
                if let Some(n) = number {
                    LOOK[0].store(n, Relaxed);
                }
            }
            "jason_look" => {
                if let Some(n) = number {
                    LOOK[1].store(n, Relaxed);
                }
            }
            "lucia" => {
                if let Some(i) = named(0) {
                    CHARACTER[0].store(i, Relaxed);
                }
            }
            "jason" => {
                if let Some(i) = named(1) {
                    CHARACTER[1].store(i, Relaxed);
                }
            }
            _ => {}
        }
    }
}

pub fn set_look(lead: usize, n: usize) {
    let _held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    LOOK[lead].store(n.min(127), Relaxed);
    WARDROBE[lead].store(0, Relaxed);
    save();
}

pub fn set_character(lead: usize, index: usize) {
    let _held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    CHARACTER[lead].store(index.min(roster(lead).len() - 1), Relaxed);
    LOOK[lead].store(0, Relaxed);
    if character(lead).key != 0 {
        SWAPPED[lead].store(true, Relaxed);
        let id = character(lead).id;
        if let Ok(mut r) = RECENT.lock() {
            r[lead].retain(|x| *x != id);
            r[lead].insert(0, id);
            r[lead].truncate(5);
        }
    }
    save();
}

/// Temporary in-memory preview for the picker (Tab / LB): applies immediately on-screen without
/// modifying `protagonist-swap.ini`, `recent`, or `was_swapped`.
pub fn set_character_preview(lead: usize, index: usize, look_index: usize) {
    CHARACTER[lead].store(index.min(roster(lead).len() - 1), Relaxed);
    LOOK[lead].store(look_index.min(127), Relaxed);
}

pub fn set_wardrobe(lead: usize, w: Wardrobe) {
    let _held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    WARDROBE[lead].store(
        match w {
            Wardrobe::Off => 0,
            Wardrobe::On => 1,
            Wardrobe::Auto => 2,
        },
        Relaxed,
    );
    save();
}

pub fn set_lucia_clothes(on: bool) {
    let _held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    LUCIA_CLOTHES.store(on, Relaxed);
    save();
}

pub fn set_swap_places(on: bool) {
    let _held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    PLACES.store(on, Relaxed);
    save();
}

pub fn set_restore(off: bool) {
    let _held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    RESTORE.store(off, Relaxed);
    save();
}

fn save() {
    let Some(path) = file() else { return };
    let tmp = path.with_extension("ini.new");
    if std::fs::write(&tmp, text_now()).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}
