//! Mod settings: `protagonist-swap.ini` beside the DLL, reloaded every second while the game
//! runs and updated live from the F5 overlay menu. Supports all 312 known story characters for
//! both Lucia and Jason, plus Mandy Love's `lucia_clothes` clothing merge and `=` naked toggle.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Wardrobe {
    Off,
    On,
    Auto,
}

/// A character a lead can wear the look of: id, display name, 64-bit model key, gender tag, and verified outfit count.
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

/// Groups in the F5 character picker.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Group {
    Own,
    Main,
    Same,
    Unknown,
    Other,
}

/// All known characters for a lead: lead herself/himself, main cast, cross-lead, then all 312
/// known story characters grouped by gender.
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
#[allow(dead_code)]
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

/// Kept off to preserve stable voice/melee/HUD on the lead's own skeleton.
static BODY: [AtomicBool; LEADS] = [AtomicBool::new(false), AtomicBool::new(false)];
pub const BODY_SWITCH: bool = false;

pub fn body_theirs(lead: usize) -> bool {
    BODY_SWITCH && BODY[lead].load(Relaxed)
}

fn body_text(lead: usize) -> &'static str {
    if BODY[lead].load(Relaxed) { "theirs" } else { "own" }
}

/// Default live-preview overlay key: F11 (`0x7A`, avoids VISF F5 and VODKA F7/F9/F10).
static MENU_KEY: AtomicU16 = AtomicU16::new(0x7A);
/// Whether the free-roam live 3D preview overlay (F11) is enabled.
static OVERLAY_ENABLED: AtomicBool = AtomicBool::new(true);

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
; VI Character Swap (基于 Cosatal/Mandy-love 独立二开，支持全部 312 个已知角色)
; 请在暂停菜单 -> 模组设置 -> 角色替换 中切换角色；或在游戏画面按 F11 打开左侧实时 3D 预览浮窗（已移除 F5 冲突）。
; mod: on / off（卸载前请先设为 off，进游戏保存并读档一次，切换双主角各保存一次再删除文件）。
; lucia / jason: 角色 id（如 lucia、mandy、vicki、baelux、roxy、cal、raul...），lucia_look / jason_look 为服装编号。
; wardrobe / jason_wardrobe: on（允许衣橱/商店穿衣）或 off（固定使用角色自身服装编号）。
; lucia_clothes: on（允许替换后的女性角色直接穿戴露西娅的存档/剧情/衣橱服装，需开启 wardrobe）。
; swap_places: on（防重影：过场中遇到该 NPC 时自动替换为主角，避免同屏出现两个相同角色）。
; overlay: on / off（是否启用 F11 实时 3D 预览浮窗）；menu_key: 浮窗快捷键（默认 F11）。
";

pub fn file() -> Option<PathBuf> {
    crate::SELF_PATH.get().map(|p| p.with_file_name("protagonist-swap.ini"))
}

fn text_now() -> String {
    let head: String = HEAD.lines().map(|l| format!("{l}\r\n")).collect();
    format!(
        "{head}mod = {}\r\nlucia = {}\r\nlucia_look = {}\r\nwardrobe = {}\r\nlucia_clothes = {}\r\njason = {}\r\njason_look = {}\r\njason_wardrobe = {}\r\nswap_places = {}\r\noverlay = {}\r\nmenu_key = {}\r\nlucia_recent = {}\r\njason_recent = {}\r\nlucia_was_swapped = {}\r\njason_was_swapped = {}\r\nlucia_body = {}\r\njason_body = {}\r\n",
        if restore() { "off" } else { "on" },
        character(0).id,
        look(0),
        if wardrobe(0) == Wardrobe::Off { "off" } else { "on" },
        if lucia_clothes() { "on" } else { "off" },
        character(1).id,
        look(1),
        if wardrobe(1) == Wardrobe::Off { "off" } else { "on" },
        if swap_places() { "on" } else { "off" },
        if overlay_enabled() { "on" } else { "off" },
        menu_key_name(),
        recent_text(0),
        recent_text(1),
        if swapped(0) { "yes" } else { "no" },
        if swapped(1) { "yes" } else { "no" },
        body_text(0),
        body_text(1),
    )
}

fn summary() -> String {
    format!(
        "settings: mod {}, Lucia as {} look {}, wardrobe {:?}, lucia_clothes {}, Jason as {} look {}, wardrobe {:?}, swap_places {}",
        if restore() { "OFF" } else { "ON" },
        character(0).id,
        look(0),
        wardrobe(0),
        if lucia_clothes() { "ON" } else { "OFF" },
        character(1).id,
        look(1),
        wardrobe(1),
        if swap_places() { "ON" } else { "OFF" }
    )
}

pub fn reload() -> Option<String> {
    let _held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    let path = file()?;
    if !path.exists() {
        let _ = std::fs::write(&path, text_now());
    }
    let text = std::fs::read_to_string(&path).ok()?;
    let before = summary();
    for line in text.lines() {
        let line = line.split(';').next().unwrap_or("").trim();
        let Some((k, v)) = line.split_once('=') else { continue };
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim().to_ascii_lowercase());
        let number = v.parse::<usize>().ok().filter(|n| *n < 64);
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
            "swap_places" => PLACES.store(matches!(v.as_str(), "on" | "1"), Relaxed),
            "lucia_body" => BODY[0].store(v == "theirs", Relaxed),
            "jason_body" => BODY[1].store(v == "theirs", Relaxed),
            "overlay" => OVERLAY_ENABLED.store(!matches!(v.as_str(), "off" | "0"), Relaxed),
            "menu_key" => {
                // Migrate legacy F5 (0x74) -> F11 (0x7A) so it never collides with VISF.
                let k = parse_menu_key(&v).unwrap_or(0x7A);
                MENU_KEY.store(if k == 0x74 { 0x7A } else { k }, Relaxed);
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
    for lead in 0..LEADS {
        if character(lead).key != 0 && !SWAPPED[lead].swap(true, Relaxed) {
            save();
        }
    }
    let after = summary();
    (after != before).then_some(after)
}

pub fn set_look(lead: usize, n: usize) {
    let _held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    LOOK[lead].store(n.min(63), Relaxed);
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
