//! 汉化版 F5 头像网格菜单（复刻 Protagonist Swap 2.4/2.5 的双卡片 + 4 列圆形头像网格设计，
//! 全面中文化并保留 `服装融合`、`穿搭档案`、`按 Tab/LB 即时预览` 以及 313 角色真实服装套数标注）。
//!
//! 菜单是叠加在游戏窗口左上角的独立无焦点透明 Win32 窗口，使用纯 GDI + 32 位 DIB 抗锯齿绘制，
//! 不干扰渲染管线、DLSS/帧生成，并在所有运行器（VODKA / Larp More Better / VISE / Darner）上表现一致。
//! 打开菜单时由 `iat.rs` 自动屏蔽键盘与 Xbox 手柄按键，防止误触游戏内角色或手机。

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, ClientToScreen, CreateCompatibleDC,
    CreateDIBSection, CreateFontW, CreateRoundRectRgn, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    EndPaint, GdiFlush, GetTextExtentPoint32W, HBITMAP, HDC, HGDIOBJ, IntersectClipRect,
    InvalidateRect, PAINTSTRUCT, RestoreDC, SRCCOPY, SaveDC, SelectObject, SetBkMode, SetTextColor,
    SetWindowRgn, TRANSPARENT, TextOutW,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_BACK, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT,
    VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::Input::XboxController::{
    XINPUT_GAMEPAD_A, XINPUT_GAMEPAD_B, XINPUT_GAMEPAD_DPAD_DOWN, XINPUT_GAMEPAD_DPAD_LEFT,
    XINPUT_GAMEPAD_DPAD_RIGHT, XINPUT_GAMEPAD_DPAD_UP, XINPUT_GAMEPAD_LEFT_SHOULDER,
    XINPUT_GAMEPAD_RIGHT_SHOULDER, XINPUT_GAMEPAD_X, XINPUT_GAMEPAD_Y, XINPUT_STATE,
    XInputGetState,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DispatchMessageW, EnumWindows, GetClientRect,
    GetForegroundWindow, GetWindowThreadProcessId, HWND_TOPMOST, IsWindowVisible, LWA_ALPHA, MSG,
    MSLLHOOKSTRUCT, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_ALLINPUT,
    RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetLayeredWindowAttributes,
    SetWindowPos, SetWindowsHookExW, ShowWindow, TranslateMessage, UnhookWindowsHookEx,
    WH_MOUSE_LL, WM_MOUSEWHEEL, WM_PAINT, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::grid::{self, Grid, Move};
use crate::pics;
use crate::settings::{self, Group, Profiles, Wardrobe};

static OPEN: AtomicBool = AtomicBool::new(false);
/// 主界面当前选中的行索引。
static ROW: AtomicUsize = AtomicUsize::new(0);
static OVERLAY: AtomicUsize = AtomicUsize::new(0);
/// 头像网格选择器：0 关闭，1 为露西娅选角，2 为杰森选角。
static PICK: AtomicUsize = AtomicUsize::new(0);
static PICK_AT: AtomicUsize = AtomicUsize::new(0);
static PICK_COLUMN: AtomicUsize = AtomicUsize::new(0);
static PICK_SCROLL: AtomicI32 = AtomicI32::new(0);
static QUERY: Mutex<String> = Mutex::new(String::new());
static WHEEL: AtomicI32 = AtomicI32::new(0);
/// 最近一次操作是否使用 Xbox 手柄（据此动态切换底部键帽提示）。
static PAD: AtomicBool = AtomicBool::new(false);
/// 热键录制状态（点击「菜单热键」后等待下一个键盘按键）。
static CAPTURE: AtomicBool = AtomicBool::new(false);
/// 选角器按 `Tab` / `LB` 临时预览状态：保存原始 (lead, character_index, look_index)。
static PREVIEW_ORIGIN: Mutex<Option<(usize, usize, usize)>> = Mutex::new(None);
static PREVIEW_ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn is_open() -> bool {
    OPEN.load(Relaxed)
}

/// 选角网格是否打开（此时拦截所有键盘按键与鼠标滚轮）。
pub fn picking() -> bool {
    OPEN.load(Relaxed) && PICK.load(Relaxed) != 0
}

/// 是否正在录制新的菜单快捷键。
pub fn capturing() -> bool {
    OPEN.load(Relaxed) && CAPTURE.load(Relaxed)
}

/// 是否正在进行未确认的临时预览（避免 `wears::Lead::switched` 覆盖穿搭档案）。
pub fn previewing() -> bool {
    PREVIEW_ACTIVE.load(Relaxed)
}

// 配色方案（与 Protagonist Swap 2.4/2.5 保持完全一致的中性暗灰 + 标志性品红高亮 + 琥珀提示）
const PAGE: u32 = rgb(0x14, 0x14, 0x15);
const CARD: u32 = rgb(0x19, 0x19, 0x1B);
const RAISED: u32 = rgb(0x23, 0x23, 0x25);
const HAIR: u32 = rgb(0x25, 0x25, 0x26);
const SHINE: u32 = rgb(0x30, 0x30, 0x32);
const DISC: u32 = rgb(0x2C, 0x2C, 0x30);
const TEXT: u32 = rgb(0xED, 0xED, 0xED);
const SECOND: u32 = rgb(0xA1, 0xA1, 0xA6);
const MUTED: u32 = rgb(0x85, 0x85, 0x8B);
const ACCENT: u32 = rgb(0xE0, 0x38, 0x7F);
const CAUTION: u32 = rgb(0xD9, 0xA0, 0x5B);

// 尺寸布局（与 2.4/2.5 紧凑左上角面板一致，拉高 MOST_HEIGHT 以容纳中文双卡全部开关）
const WIDTH: i32 = 400;
const HEAD_H: i32 = 48;
const EDGE: i32 = 20;
const CARD_X: i32 = 8;
const CARD_W: i32 = WIDTH - 2 * CARD_X;
const ITEM_X: i32 = CARD_X + 4;
const ITEM_W: i32 = CARD_W - 8;
const ROLE_H: i32 = 76;
const ROW_H: i32 = 32;
const FOOT_H: i32 = 86;
const PICK_TOP: i32 = HEAD_H + 12 + 36 + 4;
const PICK_HEIGHT: i32 = PICK_TOP + grid::VIEW_H + 72 + 48;
const MOST_HEIGHT: i32 = 820;

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Item {
    Plays(usize),
    Outfit(usize),
    Wardrobe(usize),
    LuciaClothes,
    Moves(usize),
    Places,
    Profiles,
    Mod,
    MenuKey,
    OwnBody,
}

fn under(lead: usize) -> Vec<Item> {
    let key = settings::character(lead).key;
    if key == 0 {
        return vec![Item::Moves(lead)];
    }
    let mut list = vec![Item::Outfit(lead), Item::Wardrobe(lead)];
    if lead == 0 && !settings::other_kind(0, settings::character_index(0)) {
        list.push(Item::LuciaClothes);
    }
    list.push(Item::Moves(lead));
    list
}

fn items() -> Vec<Item> {
    let mut list = Vec::new();
    for lead in 0..settings::LEADS {
        list.push(Item::Plays(lead));
        list.extend(under(lead));
    }
    list.extend([
        Item::Places,
        Item::Profiles,
        Item::Mod,
        Item::MenuKey,
        Item::OwnBody,
    ]);
    list
}

fn layout() -> (Vec<(Item, RECT)>, Vec<RECT>, i32) {
    let (mut places, mut cards) = (Vec::new(), Vec::new());
    let item = |y: i32, h: i32| RECT {
        left: ITEM_X,
        top: y,
        right: ITEM_X + ITEM_W,
        bottom: y + h,
    };
    let mut y = HEAD_H + 8;
    let mut card = |rows: Vec<(Item, i32)>, y: &mut i32| {
        let top = *y;
        *y += 4;
        for (it, h) in rows {
            places.push((it, item(*y, h)));
            *y += h;
        }
        *y += 4;
        cards.push(RECT {
            left: CARD_X,
            top,
            right: CARD_X + CARD_W,
            bottom: *y,
        });
        *y += 8;
    };
    for lead in 0..settings::LEADS {
        let mut rows = vec![(Item::Plays(lead), ROLE_H)];
        rows.extend(under(lead).into_iter().map(|it| (it, ROW_H)));
        card(rows, &mut y);
    }
    card(
        vec![
            (Item::Places, ROW_H),
            (Item::Profiles, ROW_H),
            (Item::Mod, ROW_H),
            (Item::MenuKey, ROW_H),
            (Item::OwnBody, ROW_H),
        ],
        &mut y,
    );
    (places, cards, y + FOOT_H)
}

fn height() -> i32 {
    if picking() {
        PICK_HEIGHT
    } else {
        layout().2.min(MOST_HEIGHT)
    }
}

fn lead_name(lead: usize) -> &'static str {
    ["露西娅", "杰森"][lead]
}

fn lead_en(lead: usize) -> &'static str {
    ["Lucia", "Jason"][lead]
}

fn short_name(lead: usize) -> String {
    let c = settings::character(lead);
    if c.key == 0 {
        return lead_name(lead).to_string();
    }
    c.name.split(' ').next().unwrap_or(c.name).chars().take(14).collect()
}

fn plays_text(lead: usize) -> &'static str {
    let c = settings::character(lead);
    if c.key == 0 {
        ["原主角", "原主角"][lead]
    } else {
        c.name
    }
}

fn plays_note(lead: usize) -> &'static str {
    if settings::character(lead).key == 0 {
        return "";
    }
    match crate::wears::status(lead) {
        crate::wears::NO_LOOKS => CANNOT,
        crate::wears::NOT_FOUND => "当前版本未找到",
        _ if settings::other_kind(lead, settings::character_index(lead)) => "实验性",
        _ => "",
    }
}

const CANNOT: &str = "无可用服装";

static NO_OUTFITS: Mutex<Vec<u64>> = Mutex::new(Vec::new());

fn tried(key: u64, status: usize) {
    let Ok(mut none) = NO_OUTFITS.lock() else { return };
    match status {
        crate::wears::NO_LOOKS if !none.contains(&key) => none.push(key),
        crate::wears::READY => none.retain(|k| *k != key),
        _ => {}
    }
}

fn note_on(lead: usize, who: usize) -> &'static str {
    let key = settings::roster(lead).get(who).map_or(0, |c| c.key);
    if who == settings::character_index(lead) {
        plays_note(lead)
    } else if NO_OUTFITS.lock().is_ok_and(|n| n.contains(&key)) {
        CANNOT
    } else if settings::other_kind(lead, who) {
        "实验性"
    } else {
        ""
    }
}

fn outfits(lead: usize) -> usize {
    let live = crate::wears::looks(lead);
    let base = if live > 0 {
        live
    } else {
        settings::character(lead).looks as usize
    };
    match base {
        0 => 0,
        n => n + crate::wears::extra_looks(lead),
    }
}

fn item_text(item: Item) -> (&'static str, String) {
    let on_off = |on: bool| if on { "开启".to_string() } else { "关闭".to_string() };
    match item {
        Item::Plays(lead) => (["露西娅扮演", "杰森扮演"][lead], plays_text(lead).to_string()),
        Item::Outfit(lead) => {
            let live = crate::wears::looks(lead);
            let own = if live > 0 {
                live
            } else {
                settings::character(lead).looks as usize
            };
            let n = outfits(lead);
            let look = if n == 0 {
                settings::look(lead)
            } else {
                settings::look(lead).min(n - 1)
            };
            (
                "预设服装",
                if n == 0 {
                    format!("#{look}")
                } else if own > 0 && look >= own {
                    "基础皮肤".into()
                } else {
                    format!("{} / {}", look + 1, n)
                },
            )
        }
        Item::Wardrobe(lead) if settings::body_theirs(lead) => ("衣橱穿衣", "已停用".into()),
        Item::Wardrobe(lead) => ("衣橱穿衣", on_off(settings::wardrobe(lead) != Wardrobe::Off)),
        Item::LuciaClothes => ("服装融合", on_off(settings::lucia_clothes())),
        Item::Moves(lead) => (
            "格斗动作",
            match settings::moves(lead) {
                1 => lead_name(1 - lead).to_string(),
                2 => "角色自身".into(),
                _ => lead_name(lead).to_string(),
            },
        ),
        Item::Places => ("互换位置", on_off(settings::swap_places())),
        Item::Profiles => (
            "穿搭档案",
            match settings::profiles() {
                Profiles::On => "开启".into(),
                Profiles::Capture => "仅记录".into(),
                Profiles::Off => "关闭".into(),
            },
        ),
        Item::Mod => ("总开关", on_off(!settings::restore())),
        Item::MenuKey => (
            "菜单热键",
            if CAPTURE.load(Relaxed) {
                "请按新键…".into()
            } else {
                settings::menu_key_name()
            },
        ),
        Item::OwnBody => ("角色骨架", on_off(settings::own_body())),
    }
}

fn item_help(item: Item) -> String {
    match item {
        Item::Plays(lead) => format!(
            "设置{}在游戏与过场中的外观；按左右切主要角色，回车打开全部 313 人头像网格",
            lead_name(lead)
        ),
        Item::Outfit(lead) => match outfits(lead) {
            0 => format!("切换 {} 的自身预设服装（修改后自动锁定此套服装）", short_name(lead)),
            n => format!(
                "切换 {} 的自身预设服装（共 {n} 套；按 = 键可一键脱衣/穿衣）",
                short_name(lead)
            ),
        },
        Item::Wardrobe(lead) => {
            if settings::body_theirs(lead) {
                "开启「角色骨架」后停用安全屋衣橱，请使用上方预设服装切换".into()
            } else if settings::wardrobe(lead) == Wardrobe::Off {
                format!("已锁定 {} 上方选定的预设服装，不受衣橱与剧情脚本改动", short_name(lead))
            } else {
                format!(
                    "已支持即时衣橱：换角后无需读档，商店、衣橱、理发店与防弹衣立即穿在 {} 身上",
                    short_name(lead)
                )
            }
        }
        Item::LuciaClothes => {
            if settings::lucia_clothes() {
                "保留替换角色的脸和身体，直接穿戴露西娅的存档、衣橱与剧情服装".into()
            } else {
                "不融合露西娅衣物，仅使用所选角色自身的服装体系".into()
            }
        }
        Item::Moves(lead) => match settings::moves(lead) {
            1 => format!("使用{}的近战格斗动作风格（读档后生效）", lead_name(1 - lead)),
            2 => format!("使用 {} 原本的格斗动作风格（读档后生效）", short_name(lead)),
            _ => format!("保持{}原版格斗动作风格（读档后生效）", lead_name(lead)),
        },
        Item::Places => {
            if settings::swap_places() {
                "遇到所选 NPC 本人时自动替换为原主角防重影，切角或关闭后实时还原".into()
            } else {
                "不替换场景中的同名 NPC（可能出现两个相同角色同屏）".into()
            }
        }
        Item::Profiles => match settings::profiles() {
            Profiles::On => "按角色独立保留穿搭：切到其他角色再切回时自动恢复原穿搭（同次游玩内生效）".into(),
            Profiles::Capture => "仅后台记录各角色穿搭文件，不自动覆写衣橱（安全模式）".into(),
            Profiles::Off => "关闭按角色穿搭档案功能".into(),
        },
        Item::OwnBody => {
            "使用角色自身真实骨架与身高比例；将停用衣橱且部分搭档剧情可能异常（读档后生效）".into()
        }
        Item::Mod => {
            if settings::restore() {
                "Mod 已关闭：露西娅与杰森均恢复为游戏原版外观".into()
            } else {
                "Mod 已启用（卸载前请先设为关闭，保存并读档一次后再删除文件）".into()
            }
        }
        Item::MenuKey => {
            if CAPTURE.load(Relaxed) {
                if PAD.load(Relaxed) {
                    "请按下键盘上的新快捷键（按 B 取消并保留原键）".into()
                } else {
                    "请按下新的菜单快捷键（按 Esc 取消并保留原键）".into()
                }
            } else {
                "设置打开/关闭本菜单的键盘热键；按回车或左右开始重新绑定".into()
            }
        }
    }
}

fn change(item: Item, step: i32) {
    match item {
        Item::Plays(lead) => {
            let n = settings::quick(lead) as i32;
            let at = settings::character_index(lead) as i32;
            let to = if at >= n { 0 } else { (at + step).rem_euclid(n) };
            settings::set_character(lead, to as usize);
            crate::log(&format!(
                "menu: {} plays as {}",
                lead_en(lead),
                settings::character(lead).name
            ));
        }
        Item::Outfit(lead) => {
            let n = match outfits(lead) {
                0 => 32,
                n => n as i32,
            };
            let look = (settings::look(lead) as i32 + step).rem_euclid(n) as usize;
            settings::set_look(lead, look);
            crate::log(&format!("menu: {}'s look {look}", lead_en(lead)));
        }
        Item::Wardrobe(lead) if settings::body_theirs(lead) => {}
        Item::Wardrobe(lead) => {
            let on = if lead == 0 { Wardrobe::Auto } else { Wardrobe::On };
            let w = if settings::wardrobe(lead) == Wardrobe::Off {
                on
            } else {
                Wardrobe::Off
            };
            settings::set_wardrobe(lead, w);
            crate::log(&format!(
                "menu: {}'s wardrobe {}",
                lead_en(lead),
                if w == Wardrobe::Off { "OFF" } else { "ON" }
            ));
        }
        Item::LuciaClothes => {
            settings::set_lucia_clothes(!settings::lucia_clothes());
            crate::log(&format!(
                "menu: lucia_clothes {}",
                if settings::lucia_clothes() { "ON" } else { "OFF" }
            ));
        }
        Item::Moves(lead) => {
            settings::set_moves(lead, (i32::from(settings::moves(lead)) + step).rem_euclid(3) as u8);
            crate::log(&format!(
                "menu: {}'s moves {}",
                lead_en(lead),
                ["own", "other", "theirs"][settings::moves(lead) as usize]
            ));
        }
        Item::Places => {
            settings::set_swap_places(!settings::swap_places());
            crate::log(&format!(
                "menu: swap places {}",
                if settings::swap_places() { "ON" } else { "OFF" }
            ));
        }
        Item::Profiles => {
            let next = match (settings::profiles(), step >= 0) {
                (Profiles::Off, true) | (Profiles::On, false) => Profiles::Capture,
                (Profiles::Capture, true) | (Profiles::Off, false) => Profiles::On,
                (Profiles::On, true) | (Profiles::Capture, false) => Profiles::Off,
            };
            settings::set_profiles(next);
            crate::log(&format!("menu: wardrobe_profiles {next:?}"));
        }
        Item::Mod => {
            settings::set_restore(!settings::restore());
            crate::log(&format!(
                "menu: mod {}",
                if settings::restore() { "OFF" } else { "ON" }
            ));
        }
        Item::OwnBody => {
            settings::set_own_body(!settings::own_body());
            crate::log(&format!(
                "menu: own_body {}",
                if settings::own_body() { "ON" } else { "OFF" }
            ));
        }
        Item::MenuKey => {
            CAPTURE.store(true, Relaxed);
            crate::log("menu: waiting for a new menu key");
        }
    }
}

type Groups = Vec<(&'static str, Vec<usize>)>;

fn group_name(lead: usize, group: Group) -> &'static str {
    match group {
        Group::Own | Group::Main => "主要角色",
        Group::Same => ["女性角色", "男性角色"][lead],
        Group::Unknown => "其他角色",
        Group::Other => ["男性角色（露西娅实验性）", "女性角色（杰森实验性）"][lead],
    }
}

fn groups(lead: usize, typed: &str, recent: &[usize], has: impl Fn(usize) -> bool) -> Groups {
    let q = typed.to_lowercase();
    let mut found: Vec<(bool, bool, usize)> = Vec::new();
    for (i, c) in settings::roster(lead).iter().enumerate() {
        let name = c.name.to_lowercase();
        let begins = q.is_empty() || name.split(' ').any(|word| word.starts_with(&q));
        if begins || name.contains(&q) || c.id.contains(&q) {
            found.push((!begins, !has(i), i));
        }
    }
    found.sort();
    let mut out = Vec::new();
    if q.is_empty() && !recent.is_empty() {
        out.push(("最近使用", recent.to_vec()));
    }
    for group in [Group::Main, Group::Same, Group::Unknown, Group::Other] {
        let of = |i: usize| match settings::group(lead, i) {
            Group::Own => Group::Main,
            g => g,
        };
        let who: Vec<usize> = found.iter().map(|f| f.2).filter(|i| of(*i) == group).collect();
        if !who.is_empty() {
            out.push((group_name(lead, group), who));
        }
    }
    out
}

fn chosen_of(groups: &Groups, at: usize) -> Option<(&'static str, usize)> {
    groups.iter().flat_map(|g| g.1.iter().map(|i| (g.0, *i))).nth(at)
}

fn grid_of(groups: &Groups) -> Grid {
    Grid::new(&groups.iter().map(|g| g.1.len()).collect::<Vec<_>>())
}

fn picture_of(lead: usize, i: usize) -> Option<usize> {
    static OF: [OnceLock<Vec<Option<usize>>>; settings::LEADS] = [OnceLock::new(), OnceLock::new()];
    *OF[lead]
        .get_or_init(|| settings::roster(lead).iter().map(|c| pics::place(c.id)).collect())
        .get(i)?
}

static PICTURED: Mutex<(usize, Vec<bool>)> = Mutex::new((0, Vec::new()));

fn ask_pictured() {
    if let Ok(mut p) = PICTURED.lock() {
        *p = (pics::order(), pics::all_that_have());
    }
}

fn shown_groups(lead: usize) -> Groups {
    let pictured = PICTURED.lock().map(|p| p.1.clone()).unwrap_or_default();
    let has = |i| picture_of(lead, i).is_some_and(|at| pictured.get(at) == Some(&true));
    groups(lead, &query(), &settings::recent(lead), has)
}

fn query() -> String {
    QUERY.lock().map(|q| q.clone()).unwrap_or_default()
}

fn choose(grid: &Grid, (at, column): (usize, usize), to_top: bool) {
    PICK_AT.store(at, Relaxed);
    PICK_COLUMN.store(column, Relaxed);
    PICK_SCROLL.store(grid.follow(at, PICK_SCROLL.load(Relaxed), to_top), Relaxed);
}

fn choose_one(groups: &Groups, group: &str, who: usize) {
    let all = || groups.iter().flat_map(|g| g.1.iter().map(|i| (g.0, *i)));
    let at = all()
        .position(|c| c == (group, who))
        .or_else(|| all().position(|c| c.1 == who))
        .unwrap_or(0);
    let grid = grid_of(groups);
    choose(&grid, (at, grid.column(at)), false);
}

fn cancel_preview() {
    let origin = PREVIEW_ORIGIN.lock().ok().and_then(|mut o| o.take());
    if let Some((lead, idx, look)) = origin {
        settings::set_character_preview(lead, idx, look);
    }
    PREVIEW_ACTIVE.store(false, Relaxed);
}

fn trigger_preview(lead: usize, who: usize) {
    if settings::own_body() {
        return;
    }
    if let Ok(mut origin) = PREVIEW_ORIGIN.lock() {
        if origin.is_none() {
            *origin = Some((lead, settings::character_index(lead), settings::look(lead)));
        }
    }
    PREVIEW_ACTIVE.store(true, Relaxed);
    settings::set_character_preview(lead, who, 0);
}

fn open_picker(lead: usize) {
    cancel_preview();
    if let Ok(mut q) = QUERY.lock() {
        q.clear();
    }
    ask_pictured();
    WHEEL.store(0, Relaxed);
    PICK_SCROLL.store(0, Relaxed);
    choose_one(&shown_groups(lead), "", settings::character_index(lead));
    PICK.store(lead + 1, Relaxed);
}

#[derive(Clone, Copy, PartialEq)]
enum At {
    Left,
    Right,
    Middle,
}

type Font = *mut core::ffi::c_void;

struct Draw {
    dc: HDC,
    picture: HBITMAP,
    before: HGDIOBJ,
    bits: *mut u32,
    clip: Cell<RECT>,
    title: Font,
    name: Font,
    name_small: Font,
    normal: Font,
    note: Font,
    small: Font,
    key: Font,
    initials: [Font; 3],
}

const WHOLE: RECT = RECT {
    left: 0,
    top: 0,
    right: WIDTH,
    bottom: MOST_HEIGHT,
};

impl Draw {
    fn new(like: HDC) -> Option<Draw> {
        let font = |face: &str, size: i32, weight: i32| {
            let face = wide(&format!("{face}\0"));
            unsafe { CreateFontW(-size, 0, 0, 0, weight, 0, 0, 0, 0, 0, 0, 5, 0, face.as_ptr()) }
        };
        unsafe {
            let dc = CreateCompatibleDC(like);
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            (info.bmiHeader.biWidth, info.bmiHeader.biHeight) = (WIDTH, -MOST_HEIGHT);
            (info.bmiHeader.biPlanes, info.bmiHeader.biBitCount) = (1, 32);
            let mut bits = std::ptr::null_mut();
            let picture =
                CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            if dc.is_null() || picture.is_null() || bits.is_null() {
                DeleteObject(picture);
                DeleteDC(dc);
                return None;
            }
            let before = SelectObject(dc, picture);
            SetBkMode(dc, TRANSPARENT as i32);
            Some(Draw {
                dc,
                picture,
                before,
                bits: bits.cast(),
                clip: Cell::new(WHOLE),
                title: font("Microsoft YaHei UI", 15, 600),
                name: font("Microsoft YaHei UI", 21, 600),
                name_small: font("Microsoft YaHei UI", 18, 600),
                normal: font("Microsoft YaHei UI", 14, 400),
                note: font("Microsoft YaHei UI", 12, 400),
                small: font("Microsoft YaHei UI", 12, 400),
                key: font("Microsoft YaHei UI", 11, 400),
                initials: pics::SIZES.map(|d| font("Bahnschrift", d * 25 / 64, 400)),
            })
        }
    }

    fn cover(&self, r: RECT, radius: i32, ink: impl Fn(i32, i32) -> u32) {
        let (clip, radius) = (
            self.clip.get(),
            radius.min((r.right - r.left) / 2).min((r.bottom - r.top) / 2).max(0) as f32,
        );
        let (left, right) = (r.left.max(clip.left).max(0), r.right.min(clip.right).min(WIDTH));
        let (top, bottom) =
            (r.top.max(clip.top).max(0), r.bottom.min(clip.bottom).min(MOST_HEIGHT));
        if left >= right {
            return;
        }
        let into = |at: i32, from: i32, to: i32| {
            let at = at as f32 + 0.5;
            (from as f32 + radius - at).max(at - (to as f32 - radius)).max(0.0)
        };
        unsafe { GdiFlush() };
        for y in top..bottom {
            let row = unsafe {
                std::slice::from_raw_parts_mut(
                    self.bits.add((y * WIDTH + left) as usize),
                    (right - left) as usize,
                )
            };
            let down = into(y, r.top, r.bottom);
            for (x, to) in (left..right).zip(row) {
                let across = if down > 0.0 { into(x, r.left, r.right) } else { 0.0 };
                let share = if across > 0.0 {
                    ((radius - across.hypot(down) + 0.5).clamp(0.0, 1.0) * 256.0) as u32
                } else {
                    256
                };
                if share != 0 {
                    *to = mix(*to, ink(x, y), share);
                }
            }
        }
    }

    fn fill(&self, r: RECT, color: u32) {
        self.round(r, 0, color, None);
    }

    fn round(&self, r: RECT, radius: i32, color: u32, edge: Option<u32>) {
        let mut r = r;
        let mut radius = radius;
        if let Some(edge) = edge {
            let edge = pixel(edge);
            self.cover(r, radius, |_, _| edge);
            r = RECT {
                left: r.left + 1,
                top: r.top + 1,
                right: r.right - 1,
                bottom: r.bottom - 1,
            };
            radius -= 1;
        }
        let color = pixel(color);
        self.cover(r, radius, |_, _| color);
    }

    fn within(&self, r: RECT, draw: impl FnOnce()) {
        self.clip.set(r);
        unsafe {
            let saved = SaveDC(self.dc);
            IntersectClipRect(self.dc, r.left, r.top, r.right, r.bottom);
            draw();
            RestoreDC(self.dc, saved);
        }
        self.clip.set(WHOLE);
    }

    fn face(&self, x: i32, y: i32, size: usize, picture: Option<usize>, name: &str, ring: bool) {
        let d = pics::SIZES[size];
        let around = |more: i32| RECT {
            left: x - d / 2 - more,
            top: y - d / 2 - more,
            right: x - d / 2 + d + more,
            bottom: y - d / 2 + d + more,
        };
        if ring {
            self.round(around(4), d, ACCENT, None);
            self.round(around(2), d, PAGE, None);
        }
        let r = around(0);
        match picture.and_then(pics::get).and_then(|p| p.pixels(d)) {
            Some(px) => self.cover(r, d, |x, y| {
                px.get(((y - r.top) * d + x - r.left) as usize).copied().unwrap_or(0)
            }),
            None => {
                self.round(r, d, DISC, None);
                self.text(r, At::Middle, &initials(name), SECOND, self.initials[size]);
            }
        }
    }

    fn size(&self, s: &str, font: Font) -> (i32, i32) {
        let w = wide(s);
        let mut size = SIZE { cx: 0, cy: 0 };
        unsafe {
            SelectObject(self.dc, font);
            GetTextExtentPoint32W(self.dc, w.as_ptr(), w.len() as i32, &mut size);
        }
        (size.cx, size.cy)
    }

    fn text(&self, r: RECT, at: At, s: &str, color: u32, font: Font) -> i32 {
        let room = r.right - r.left;
        let (mut s, (mut cx, cy)) = (s.to_string(), self.size(s, font));
        while cx > room && s.pop().is_some() {
            let short = format!("{}\u{2026}", s.trim_end());
            cx = self.size(&short, font).0;
            if cx <= room || s.is_empty() {
                s = short;
                break;
            }
        }
        let x = match at {
            At::Left => r.left,
            At::Right => r.right - cx,
            At::Middle => r.left + (room - cx) / 2,
        };
        let w = wide(&s);
        unsafe {
            SetTextColor(self.dc, color);
            TextOutW(self.dc, x, r.top + (r.bottom - r.top - cy) / 2, w.as_ptr(), w.len() as i32);
        }
        cx
    }

    /// 适配中文与中英混排的两行自动换行（按像素宽度切分）。
    fn wrap_two_lines(&self, s: &str, font: Font, max_w: i32) -> (String, String) {
        if self.size(s, font).0 <= max_w {
            return (s.to_string(), String::new());
        }
        let mut first = String::new();
        let mut rest_idx = 0;
        for (idx, ch) in s.char_indices() {
            let mut cand = first.clone();
            cand.push(ch);
            if self.size(&cand, font).0 <= max_w {
                first = cand;
                rest_idx = idx + ch.len_utf8();
            } else {
                break;
            }
        }
        (first, s[rest_idx..].trim_start().to_string())
    }

    fn raised(&self, r: RECT, radius: i32) {
        self.round(r, radius, SHINE, None);
        self.round(RECT { top: r.top + 1, ..r }, radius, RAISED, None);
    }

    fn key_width(&self, label: &str) -> i32 {
        (self.size(label, self.key).0 + 14).max(20)
    }

    fn keycap(&self, x: i32, y: i32, label: &str) -> i32 {
        let w = self.key_width(label);
        let r = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + 20,
        };
        self.round(r, 5, RAISED, Some(SHINE));
        self.text(r, At::Middle, label, SECOND, self.key);
        x + w
    }

    fn hint(&self, x: i32, y: i32, keys: &[&str], what: &str) -> i32 {
        let mut x = x;
        for (n, key) in keys.iter().enumerate() {
            x = self.keycap(x + if n == 0 { 0 } else { 2 }, y, key);
        }
        x += 6;
        x + self.text(
            RECT {
                left: x,
                top: y,
                right: WIDTH,
                bottom: y + 20,
            },
            At::Left,
            what,
            MUTED,
            self.small,
        ) + 12
    }

    fn hint_right(&self, right: i32, y: i32, keys: &[&str], what: &str) {
        let width: i32 = keys.iter().map(|k| self.key_width(k)).sum::<i32>()
            + 2 * (keys.len() as i32 - 1)
            + 6
            + self.size(what, self.small).0;
        self.hint(right - width, y, keys, what);
    }

    fn row(&self, r: RECT, name: &str, caution: &str, value: &str, here: bool) {
        if here {
            self.raised(r, 8);
            let mid = (r.top + r.bottom) / 2;
            self.fill(
                RECT {
                    left: r.left,
                    top: mid - 8,
                    right: r.left + 2,
                    bottom: mid + 8,
                },
                ACCENT,
            );
        }
        let inner = RECT {
            left: r.left + 12,
            right: r.right - 12,
            ..r
        };
        let left = inner.left
            + self.text(inner, At::Left, name, if here { TEXT } else { SECOND }, self.normal);
        if !caution.is_empty() {
            self.text(
                RECT {
                    left: left + 6,
                    top: r.top + 1,
                    ..inner
                },
                At::Left,
                caution,
                CAUTION,
                self.small,
            );
        }
        let mut right = inner.right;
        if here {
            right -= self.text(inner, At::Right, "\u{203A}", MUTED, self.normal) + 8;
        }
        right -= self.text(RECT { right, ..inner }, At::Right, value, TEXT, self.normal);
        if here {
            self.text(RECT { right: right - 8, ..inner }, At::Right, "\u{2039}", MUTED, self.normal);
        }
    }

    fn menu(&self) {
        self.fill(WHOLE, PAGE);
        self.round(RECT { bottom: height(), ..WHOLE }, 16, PAGE, Some(HAIR));
        self.fill(
            RECT {
                left: 1,
                top: HEAD_H - 1,
                right: WIDTH - 1,
                bottom: HEAD_H,
            },
            HAIR,
        );
        match PICK.load(Relaxed) {
            0 => self.main(),
            n => self.picker(n - 1),
        }
    }

    fn head(&self, title: &str, keys: &[&str], what: &str) {
        self.text(
            RECT {
                left: EDGE,
                top: 0,
                right: WIDTH - 120,
                bottom: HEAD_H,
            },
            At::Left,
            title,
            TEXT,
            self.title,
        );
        self.hint_right(WIDTH - EDGE, 14, keys, what);
    }

    fn main(&self) {
        let pad = PAD.load(Relaxed);
        let (places, cards, _) = layout();
        if pad {
            self.head("主角替换", &["RB", "\u{2192}"], "关闭");
        } else {
            self.head("主角替换", &[settings::menu_key_name().as_str()], "关闭");
        }
        for card in &cards {
            self.round(*card, 10, CARD, None);
        }
        let at = ROW.load(Relaxed).min(places.len() - 1);
        for (n, (item, r)) in places.iter().enumerate() {
            let here = n == at;
            let (name, value) = item_text(*item);
            let Item::Plays(lead) = *item else {
                let warn = if *item == Item::OwnBody { "实验性" } else { "" };
                self.row(*r, name, warn, &value, here);
                continue;
            };
            if here {
                self.raised(*r, 8);
            }
            let c = settings::character(lead);
            let picture = picture_of(lead, settings::character_index(lead));
            self.face(
                r.left + 40,
                r.top + ROLE_H / 2,
                1,
                picture,
                if c.key == 0 { lead_en(lead) } else { c.name },
                here,
            );
            let inner = RECT {
                left: r.left + 82,
                top: r.top,
                right: r.right - 12,
                bottom: r.bottom,
            };
            let top = RECT {
                top: r.top + 16,
                bottom: r.top + 32,
                ..inner
            };
            let used = self.text(top, At::Left, name, MUTED, self.small);
            let note = plays_note(lead);
            self.text(RECT { left: top.left + used + 10, ..top }, At::Right, note, CAUTION, self.small);
            let mut right = inner.right;
            if here {
                let key = if pad { "A" } else { "Enter" };
                let label = "全部";
                let (y, width) = (
                    if note.is_empty() { r.top + 29 } else { r.top + 37 },
                    self.key_width(key) + 6 + self.size(label, self.small).0,
                );
                self.hint(right - width, y, &[key], label);
                right -= width + 8;
            }
            self.text(
                RECT {
                    top: r.top + 32,
                    bottom: r.top + 60,
                    right,
                    ..inner
                },
                At::Left,
                &value,
                TEXT,
                self.name,
            );
        }
        let top = cards.last().map_or(HEAD_H, |c| c.bottom) + 10;
        let help = item_help(places[at].0);
        let (first, second) = self.wrap_two_lines(&help, self.note, WIDTH - 2 * EDGE);
        self.text(
            RECT {
                left: EDGE,
                top,
                right: WIDTH - EDGE,
                bottom: top + 19,
            },
            At::Left,
            &first,
            SECOND,
            self.note,
        );
        self.text(
            RECT {
                left: EDGE,
                top: top + 18,
                right: WIDTH - EDGE,
                bottom: top + 37,
            },
            At::Left,
            &second,
            SECOND,
            self.note,
        );
        let y = top + 27 + if second.is_empty() { 0 } else { 18 };
        let x = self.hint(EDGE, y, &[if pad { "十字键" } else { "\u{2191}\u{2193}" }], "移动");
        if let Item::Plays(_) = places[at].0 {
            let x = self.hint(x, y, &["\u{2190}\u{2192}"], "主要");
            self.hint(x, y, &[if pad { "A" } else { "Enter" }], "全部角色");
        } else {
            self.hint(x, y, &["\u{2190}\u{2192}"], "切换");
        }
    }

    fn picker(&self, lead: usize) {
        let (pad, roster, typed, groups) =
            (PAD.load(Relaxed), settings::roster(lead), query(), shown_groups(lead));
        let name_of = |i: usize| {
            if i == 0 {
                "原主角"
            } else {
                roster.get(i).map_or("", |c| c.name)
            }
        };
        let face = |x: i32, y: i32, size: usize, i: usize, ring: bool| {
            self.face(
                x,
                y,
                size,
                picture_of(lead, i),
                if i == 0 { lead_en(lead) } else { name_of(i) },
                ring,
            );
        };
        self.head(["露西娅扮演", "杰森扮演"][lead], &[if pad { "B" } else { "Esc" }], "返回");

        // 搜索框
        let search = RECT {
            left: 12,
            top: HEAD_H + 12,
            right: WIDTH - 12,
            bottom: HEAD_H + 48,
        };
        self.round(search, 8, RAISED, Some(HAIR));
        let inner = RECT {
            left: search.left + 12,
            right: search.right - 12,
            ..search
        };
        let grid = grid_of(&groups);
        let total = crate::roster::ALL.len();
        let count = if typed.is_empty() {
            format!("共 {total} 人")
        } else {
            format!("{} / {total}", grid.len())
        };
        let words = RECT {
            right: inner.right - self.text(inner, At::Right, &count, MUTED, self.small) - 12,
            ..inner
        };
        let caret = words.left
            + if typed.is_empty() {
                0
            } else {
                self.text(words, At::Left, &typed, TEXT, self.normal) + 1
            };
        self.fill(
            RECT {
                left: caret,
                top: search.top + 10,
                right: caret + 1,
                bottom: search.bottom - 10,
            },
            ACCENT,
        );
        if typed.is_empty() {
            self.text(
                RECT {
                    left: caret + 6,
                    ..words
                },
                At::Left,
                "输入英文名或 ID 搜索",
                MUTED,
                self.normal,
            );
        }

        let Some((_, who)) = chosen_of(&groups, PICK_AT.load(Relaxed)) else {
            self.text(
                RECT {
                    left: 24,
                    top: PICK_TOP,
                    right: WIDTH - 24,
                    bottom: PICK_TOP + ROW_H,
                },
                At::Left,
                "未找到匹配的角色",
                SECOND,
                self.normal,
            );
            self.picker_keys(pad);
            return;
        };
        let (at, scroll) = (PICK_AT.load(Relaxed), PICK_SCROLL.load(Relaxed));
        let view = RECT {
            left: 0,
            top: PICK_TOP,
            right: WIDTH,
            bottom: PICK_TOP + grid::VIEW_H,
        };
        self.within(view, || {
            for row in &grid.rows {
                let (top, y) = (PICK_TOP + row.top() - scroll, PICK_TOP + row.y - scroll);
                if top >= view.bottom || y + grid::TILE_H <= view.top {
                    continue;
                }
                let Some((name, members)) = groups.get(row.group) else { continue };
                if row.first {
                    self.text(
                        RECT {
                            left: 24,
                            top: top + 10,
                            right: WIDTH - 24,
                            bottom: top + 28,
                        },
                        At::Left,
                        name,
                        MUTED,
                        self.small,
                    );
                }
                let start = grid
                    .rows
                    .iter()
                    .find(|r| r.group == row.group)
                    .map_or(0, |r| row.from - r.from);
                for (n, i) in members.iter().skip(start).take(row.count).enumerate() {
                    let here = row.from + n == at;
                    let left = 12 + n as i32 * grid::TILE_W;
                    if here {
                        self.raised(
                            RECT {
                                left,
                                top: y,
                                right: left + grid::TILE_W,
                                bottom: y + grid::TILE_H,
                            },
                            10,
                        );
                    }
                    face(left + grid::TILE_W / 2, y + 40, 0, *i, here);
                    let label = RECT {
                        left: left + 4,
                        top: y + 78,
                        right: left + grid::TILE_W - 4,
                        bottom: y + 94,
                    };
                    self.text(
                        label,
                        At::Middle,
                        name_of(*i),
                        if here { TEXT } else { SECOND },
                        self.small,
                    );
                }
            }
        });
        if grid.height > grid::VIEW_H {
            let track = RECT {
                left: WIDTH - 9,
                top: view.top + 4,
                right: WIDTH - 5,
                bottom: view.bottom - 4,
            };
            self.round(track, 2, CARD, None);
            let span = track.bottom - track.top;
            let size = (span * grid::VIEW_H / grid.height).max(16);
            let top = track.top + (span - size) * scroll / (grid.height - grid::VIEW_H);
            self.round(RECT { top, bottom: top + size, ..track }, 2, SHINE, None);
        }

        // 底部选中角色详情卡片
        let panel = RECT {
            left: 12,
            top: PICK_TOP + grid::VIEW_H + 8,
            right: WIDTH - 12,
            bottom: PICK_TOP + grid::VIEW_H + 72,
        };
        self.round(panel, 10, CARD, None);
        face(panel.left + 34, panel.top + 32, 2, who, false);
        let is_preview = previewing() && who == settings::character_index(lead);
        let now = !is_preview && who == settings::character_index(lead);
        let upper = RECT {
            left: panel.left + 68,
            top: panel.top + 10,
            right: panel.right - 12,
            bottom: panel.top + 34,
        };
        let lower = RECT {
            top: panel.top + 38,
            bottom: panel.top + 54,
            ..upper
        };
        let used = if is_preview {
            self.text(upper, At::Right, "预览中", CAUTION, self.small) + 12
        } else if now {
            self.text(upper, At::Right, "当前使用", MUTED, self.small) + 12
        } else {
            0
        };
        self.text(
            RECT {
                right: upper.right - used,
                ..upper
            },
            At::Left,
            name_of(who),
            TEXT,
            self.name_small,
        );
        let note = note_on(lead, who);
        let used = if note.is_empty() {
            0
        } else {
            self.text(lower, At::Right, note, CAUTION, self.small) + 12
        };
        let c = roster.get(who);
        let sub = if who == 0 {
            format!("{}原版外观", lead_name(lead))
        } else {
            let grp = group_name(lead, settings::group(lead, who));
            let short_grp = grp.split('（').next().unwrap_or(grp);
            let looks = c.map_or(0, |ch| ch.looks);
            if looks > 0 {
                format!("{short_grp} · {looks} 套服装")
            } else {
                short_grp.to_string()
            }
        };
        self.text(
            RECT {
                right: lower.right - used,
                ..lower
            },
            At::Left,
            &sub,
            MUTED,
            self.small,
        );
        self.picker_keys(pad);
    }

    fn picker_keys(&self, pad: bool) {
        let y = PICK_HEIGHT - 35;
        if pad {
            let x = self.hint(EDGE, y, &["十字键"], "移动");
            let x = self.hint(x, y, &["LB"], "预览");
            let x = self.hint(x, y, &["X", "Y"], "分组");
            self.hint(x, y, &["A"], "确认");
        } else {
            let x = self.hint(EDGE, y, &["A\u{2013}Z"], "搜索");
            let x = self.hint(x, y, &["Tab"], "预览");
            self.hint(x, y, &["Enter"], "确认");
        }
    }
}

impl Drop for Draw {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.before);
            DeleteDC(self.dc);
            DeleteObject(self.picture);
            for f in [
                self.title,
                self.name,
                self.name_small,
                self.normal,
                self.note,
                self.small,
                self.key,
            ]
            .into_iter()
            .chain(self.initials)
            {
                DeleteObject(f);
            }
        }
    }
}

const fn pixel(color: u32) -> u32 {
    (color & 0xFF) << 16 | color & 0xFF00 | color >> 16 & 0xFF
}

fn mix(under: u32, over: u32, share: u32) -> u32 {
    let part = |mask: u32| {
        ((under & mask) as u64 * (256 - share) as u64 + (over & mask) as u64 * share as u64) >> 8
    };
    (part(0xFF_00FF) as u32 & 0xFF_00FF) | (part(0x00_FF00) as u32 & 0x00_FF00)
}

fn initials(name: &str) -> String {
    let first = |word: &str| {
        word.trim_start_matches('(')
            .chars()
            .next()
            .filter(|c| c.is_alphanumeric())
    };
    name.split(' ').filter_map(first).take(2).flat_map(char::to_uppercase).collect()
}

unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
    let screen = unsafe { BeginPaint(hwnd, &mut ps) };
    if let Some(d) = Draw::new(screen) {
        d.menu();
        unsafe { BitBlt(screen, 0, 0, WIDTH, MOST_HEIGHT, d.dc, 0, 0, SRCCOPY) };
    }
    unsafe { EndPaint(hwnd, &mut ps) };
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_PAINT {
        unsafe { paint(hwnd) };
        return 0;
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

unsafe extern "system" fn mouse_seen(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && wparam as u32 == WM_MOUSEWHEEL && picking() && foreground_is_ours() {
        let info = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
        WHEEL.fetch_add(i32::from((info.mouseData >> 16) as i16), Relaxed);
        return 1;
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

fn game_window() -> HWND {
    struct Find {
        pid: u32,
        ours: usize,
        best: HWND,
        area: i64,
    }
    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> i32 {
        let f = unsafe { &mut *(lparam as *mut Find) };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == f.pid && hwnd as usize != f.ours && unsafe { IsWindowVisible(hwnd) } != 0 {
            let mut r: RECT = unsafe { std::mem::zeroed() };
            unsafe { GetClientRect(hwnd, &mut r) };
            let area = i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
            if area > f.area {
                f.area = area;
                f.best = hwnd;
            }
        }
        1
    }
    let mut f = Find {
        pid: unsafe { GetCurrentProcessId() },
        ours: OVERLAY.load(Relaxed),
        best: std::ptr::null_mut(),
        area: 0,
    };
    unsafe { EnumWindows(Some(each), &mut f as *mut Find as LPARAM) };
    f.best
}

fn foreground_is_ours() -> bool {
    let w = unsafe { GetForegroundWindow() };
    if w.is_null() {
        return false;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(w, &mut pid) };
    pid == unsafe { GetCurrentProcessId() }
}

pub fn run() {
    let class = wide("ProtagonistSwapMenuCN\0");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: unsafe { GetModuleHandleW(std::ptr::null()) },
        lpszClassName: class.as_ptr(),
        ..unsafe { std::mem::zeroed() }
    };
    unsafe { RegisterClassW(&wc) };
    let title = wide("主角替换\0");
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            WIDTH,
            MOST_HEIGHT,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            wc.hInstance,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        crate::log("menu: its window could not be made");
        return;
    }
    OVERLAY.store(hwnd as usize, Relaxed);
    unsafe { SetLayeredWindowAttributes(hwnd, 0, 242, LWA_ALPHA) };
    crate::log(&format!(
        "menu ready (CN F5 picture-grid): {} (or RB + D-pad Right) opens it",
        settings::menu_key_name()
    ));

    let mut keys_before = [false; 6];
    let mut cap_before = [false; 256];
    let mut cap_armed = false;
    // Escape, Backspace, Page Up, Page Down, Space, Tab, then A-Z and 0-9.
    let mut more: Vec<u16> = vec![VK_ESCAPE, VK_BACK, VK_PRIOR, VK_NEXT, VK_SPACE, VK_TAB];
    more.extend(0x41u16..=0x5A);
    more.extend(0x30u16..=0x39);
    let mut more_before = vec![false; more.len()];
    let mut held = [0u32; 4];
    let mut pad_before: u16 = 0;
    let mut shown = false;
    let mut frame = 0u64;
    let mut wheel_hook: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut pictures = 0;
    let mut cut_for = 0;

    loop {
        frame += 1;
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        while unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let front = foreground_is_ours();
        let vks = [settings::menu_key(), VK_UP, VK_DOWN, VK_LEFT, VK_RIGHT, VK_RETURN];
        let mut pressed = [false; 6];
        for (i, vk) in vks.iter().enumerate() {
            let down = unsafe { GetAsyncKeyState(i32::from(*vk)) } as u16 & 0x8000 != 0;
            pressed[i] = front && down && !keys_before[i];
            keys_before[i] = down;
        }
        let mut more_pressed = vec![false; more.len()];
        for (i, vk) in more.iter().enumerate() {
            let down = unsafe { GetAsyncKeyState(i32::from(*vk)) } as u16 & 0x8000 != 0;
            more_pressed[i] = front && down && !more_before[i];
            more_before[i] = down;
        }
        let mut pad: u16 = 0;
        for user in 0..4 {
            let mut st: XINPUT_STATE = unsafe { std::mem::zeroed() };
            if unsafe { XInputGetState(user, &mut st) } == 0 {
                pad = st.Gamepad.wButtons;
                break;
            }
        }
        let pad_new = pad & !pad_before;
        pad_before = pad;
        let pad_on = |b: u16| front && pad_new & b != 0;
        let arrows = [
            (VK_UP, XINPUT_GAMEPAD_DPAD_UP),
            (VK_DOWN, XINPUT_GAMEPAD_DPAD_DOWN),
            (VK_LEFT, XINPUT_GAMEPAD_DPAD_LEFT),
            (VK_RIGHT, XINPUT_GAMEPAD_DPAD_RIGHT),
        ];
        let again = std::array::from_fn::<bool, 4, _>(|i| {
            let down = unsafe { GetAsyncKeyState(i32::from(arrows[i].0)) } as u16 & 0x8000 != 0
                || pad & arrows[i].1 != 0;
            held[i] = if front && down { held[i] + 1 } else { 0 };
            held[i] > 20 && held[i] % 3 == 0
        });
        let pad_toggle = front
            && pad & XINPUT_GAMEPAD_RIGHT_SHOULDER != 0
            && pad_new & XINPUT_GAMEPAD_DPAD_RIGHT != 0;
        let key_is_pickers = picking() && more.contains(&settings::menu_key());
        let toggle =
            settings::overlay_enabled() && ((pressed[0] && !key_is_pickers) || pad_toggle);
        let mut dirty = false;

        if !settings::overlay_enabled() && OPEN.load(Relaxed) {
            cancel_preview();
            OPEN.store(false, Relaxed);
            PICK.store(0, Relaxed);
            CAPTURE.store(false, Relaxed);
            dirty = true;
        }

        let now_pics = pics::ready();
        if now_pics != pictures {
            pictures = now_pics;
            dirty = true;
        }
        for lead in 0..settings::LEADS {
            let (key, status) = (settings::character(lead).key, crate::wears::status(lead));
            if key != 0 && key == settings::character(lead).key {
                tried(key, status);
            }
        }
        let by_pad = front && pad_new != 0;
        let by_keys = pressed.iter().any(|p| *p) || more_pressed.iter().any(|p| *p);
        if (by_pad || by_keys) && PAD.swap(by_pad, Relaxed) != by_pad {
            dirty = true;
        }
        if !capturing() {
            cap_armed = false;
        }
        if capturing() {
            let mut got = None;
            let mut cancel = more_pressed[0] || pad_on(XINPUT_GAMEPAD_B) || pad_toggle;
            let mods = [0x11, 0x12, 0x5B, 0x5C]
                .iter()
                .any(|vk| unsafe { GetAsyncKeyState(*vk) } as u16 & 0x8000 != 0);
            for vk in 0x08u16..=0xFE {
                let down = unsafe { GetAsyncKeyState(i32::from(vk)) } as u16 & 0x8000 != 0;
                let edge = cap_armed && front && !mods && down && !cap_before[usize::from(vk)];
                cap_before[usize::from(vk)] = down;
                if edge {
                    if vk == 0x1B {
                        cancel = true;
                    } else if got.is_none() && settings::key_allowed(vk) {
                        got = Some(vk);
                    }
                }
            }
            cap_armed = true;
            if let Some(k) = got {
                settings::set_menu_key(k);
                keys_before[0] = true;
                CAPTURE.store(false, Relaxed);
                crate::log(&format!("menu: the menu key is now {}", settings::menu_key_name()));
                dirty = true;
            } else if cancel {
                CAPTURE.store(false, Relaxed);
                dirty = true;
            }
        } else if toggle {
            let open = !OPEN.load(Relaxed);
            if !open {
                cancel_preview();
            }
            OPEN.store(open, Relaxed);
            if open {
                pics::start();
            }
            PICK.store(0, Relaxed);
            dirty = true;
        } else if picking() {
            let lead = PICK.load(Relaxed) - 1;
            if PICTURED.lock().is_ok_and(|p| p.0 != pics::order()) {
                let was = chosen_of(&shown_groups(lead), PICK_AT.load(Relaxed));
                ask_pictured();
                if let Some((group, who)) = was {
                    choose_one(&shown_groups(lead), group, who);
                }
                dirty = true;
            }
            let mut typed = query();
            let before = typed.clone();
            if more_pressed[1] {
                typed.pop();
            }
            if more_pressed[4] && !typed.is_empty() && typed.len() < 24 {
                typed.push(' ');
            }
            for (i, vk) in more.iter().enumerate().skip(6) {
                if more_pressed[i] && typed.len() < 24 {
                    typed.push((*vk as u8 as char).to_ascii_lowercase());
                }
            }
            if typed != before {
                if let Ok(mut q) = QUERY.lock() {
                    q.clone_from(&typed);
                }
                PICK_SCROLL.store(0, Relaxed);
                choose(&grid_of(&shown_groups(lead)), (0, 0), false);
                dirty = true;
            }
            let turned = WHEEL.load(Relaxed) / 120;
            WHEEL.fetch_sub(turned * 120, Relaxed);
            let rows = if turned > 0 { Move::Up } else { Move::Down };
            let moves = [
                (pressed[1] || pad_on(XINPUT_GAMEPAD_DPAD_UP) || again[0], Move::Up),
                (pressed[2] || pad_on(XINPUT_GAMEPAD_DPAD_DOWN) || again[1], Move::Down),
                (pressed[3] || pad_on(XINPUT_GAMEPAD_DPAD_LEFT) || again[2], Move::Left),
                (pressed[4] || pad_on(XINPUT_GAMEPAD_DPAD_RIGHT) || again[3], Move::Right),
                (more_pressed[2], Move::PageUp),
                (more_pressed[3], Move::PageDown),
                (pad_on(XINPUT_GAMEPAD_X), Move::GroupBefore),
                (pad_on(XINPUT_GAMEPAD_Y), Move::GroupAfter),
            ];
            let moves = moves
                .into_iter()
                .filter(|m| m.0)
                .map(|m| m.1)
                .chain((0..turned.abs().min(100)).map(|_| rows));
            let groups = shown_groups(lead);
            let grid = grid_of(&groups);
            for go in moves {
                let to = grid.step(PICK_AT.load(Relaxed), PICK_COLUMN.load(Relaxed), go);
                choose(&grid, to, matches!(go, Move::GroupBefore | Move::GroupAfter));
                dirty = true;
            }
            // Tab / LB 按需即时预览当前高亮角色（不写入 INI）
            if more_pressed[5] || pad_on(XINPUT_GAMEPAD_LEFT_SHOULDER) {
                if let Some((_, i)) = chosen_of(&groups, PICK_AT.load(Relaxed)) {
                    trigger_preview(lead, i);
                    dirty = true;
                }
            }
            if pressed[5] || pad_on(XINPUT_GAMEPAD_A) {
                if let Some((_, i)) = chosen_of(&groups, PICK_AT.load(Relaxed)) {
                    // 结束预览状态再正式落盘，让即时衣橱/穿搭档案正常触发
                    if let Ok(mut origin) = PREVIEW_ORIGIN.lock() {
                        *origin = None;
                    }
                    PREVIEW_ACTIVE.store(false, Relaxed);
                    settings::set_character(lead, i);
                    crate::log(&format!(
                        "menu: {} plays as {} (picked from CN grid)",
                        lead_en(lead),
                        settings::character(lead).name
                    ));
                }
                PICK.store(0, Relaxed);
                dirty = true;
            } else if more_pressed[0] || pad_on(XINPUT_GAMEPAD_B) {
                cancel_preview();
                PICK.store(0, Relaxed);
                dirty = true;
            }
        } else if OPEN.load(Relaxed) {
            let list = items();
            let row = ROW.load(Relaxed).min(list.len() - 1);
            let item = list[row];
            if pressed[1] || pad_on(XINPUT_GAMEPAD_DPAD_UP) || again[0] {
                ROW.store((row + list.len() - 1) % list.len(), Relaxed);
                dirty = true;
            }
            if pressed[2] || pad_on(XINPUT_GAMEPAD_DPAD_DOWN) || again[1] {
                ROW.store((row + 1) % list.len(), Relaxed);
                dirty = true;
            }
            if pressed[3] || pad_on(XINPUT_GAMEPAD_DPAD_LEFT) {
                change(item, -1);
                dirty = true;
            }
            if pressed[4] || pad_on(XINPUT_GAMEPAD_DPAD_RIGHT) {
                change(item, 1);
                dirty = true;
            }
            if pressed[5] || pad_on(XINPUT_GAMEPAD_A) {
                match item {
                    Item::Plays(lead) => open_picker(lead),
                    _ => change(item, 1),
                }
                dirty = true;
            } else if more_pressed[0] || pad_on(XINPUT_GAMEPAD_B) {
                OPEN.store(false, Relaxed);
                dirty = true;
            }
        }

        if picking() && wheel_hook.is_null() {
            wheel_hook = unsafe {
                SetWindowsHookExW(
                    WH_MOUSE_LL,
                    Some(mouse_seen),
                    GetModuleHandleW(std::ptr::null()),
                    0,
                )
            };
        } else if !picking() && !wheel_hook.is_null() {
            unsafe { UnhookWindowsHookEx(wheel_hook) };
            wheel_hook = std::ptr::null_mut();
        }

        let want = OPEN.load(Relaxed) && front;
        if want {
            let game = game_window();
            let mut p = POINT { x: 12, y: 12 };
            if !game.is_null() {
                unsafe { ClientToScreen(game, &mut p) };
            }
            let h = height();
            if h != cut_for {
                unsafe {
                    SetWindowRgn(hwnd, CreateRoundRectRgn(0, 0, WIDTH + 1, h + 1, 32, 32), 1)
                };
                cut_for = h;
                dirty = true;
            }
            unsafe {
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    p.x,
                    p.y,
                    WIDTH,
                    h,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                )
            };
            if dirty || !shown || frame % 30 == 0 {
                unsafe { InvalidateRect(hwnd, std::ptr::null(), 0) };
            }
        } else if shown {
            unsafe { ShowWindow(hwnd, SW_HIDE) };
        }
        shown = want;
        unsafe { MsgWaitForMultipleObjects(0, std::ptr::null(), 0, 16, QS_ALLINPUT) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_groups_cover_all_313_characters() {
        for lead in 0..settings::LEADS {
            let g = groups(lead, "", &[], |_| false);
            let total: usize = g.iter().map(|(_, ids)| ids.len()).sum();
            assert_eq!(total, settings::roster(lead).len());
            assert_eq!(total, 315); // own lead + 313 story characters + other lead
        }
    }

    #[test]
    fn search_finds_mandy_vicki_and_samantha() {
        let g = groups(0, "saman", &[], |_| false);
        assert!(g.iter().flat_map(|x| x.1.iter()).any(|&i| settings::roster(0)[i].id == "samantha"));
        let g2 = groups(0, "vick", &[], |_| false);
        assert!(g2.iter().flat_map(|x| x.1.iter()).any(|&i| settings::roster(0)[i].id == "vicki"));
    }

    #[test]
    fn initials_extracts_two_letters() {
        assert_eq!(initials("Bae-Luxe"), "B");
        assert_eq!(initials("Boobie Ike"), "BI");
        assert_eq!(initials("Sam (Billy's Gang)"), "SB");
    }
}
