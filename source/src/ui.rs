//! 游戏内 F11 竖向滚动角色下拉栏（手柄 `RB + 十字键右`）。
//!
//! 独立的顶层透明无焦点 GDI 窗口，不改动游戏渲染管线（与 DLSS / 4x 帧生成 / VODKA F10 完全无冲突）。
//!
//! 按 `F11` 直接呼出 312 角色竖向滚动下拉栏：
//! - 顶部 `[露西娅]` / `[杰森]` 标签栏（`Tab` 或点击切换，默认自动选中当前操作主角），右侧 `[设置]` 快捷页；
//! - 分类筛选栏：`全部` | `推荐` | `女性` | `男性` | `多服装`（`←` / `→` 或点击切换）；
//! - 实时英文名 / ID 搜索框（直接打字即时筛选全部 312 个角色）；
//! - 竖向滚动列表（`↑` / `↓` / 鼠标滚轮 / `PgUp` / `PgDn`），滚动仅移动高亮，不自动加载模型；
//! - 仅在按 `Enter` / 手柄 `A` / 鼠标左键点击时才确认切换并写入 `protagonist-swap.ini`；
//! - `[` / `]` 切换当前角色的预设服装编号；`Esc` / `F11` / 手柄 `B` 关闭下拉栏。

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW,
    CreatePen, CreateRoundRectRgn, CreateSolidBrush, DeleteDC, DeleteObject, EndPaint, FillRect,
    GetTextExtentPoint32W, HDC, InvalidateRect, PAINTSTRUCT, PS_SOLID, RoundRect, SRCCOPY,
    SelectObject, SetBkMode, SetPixelV, SetTextColor, SetWindowRgn, TRANSPARENT, TextOutW,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_BACK, VK_DOWN, VK_ESCAPE, VK_F2, VK_LEFT, VK_NEXT, VK_OEM_4, VK_OEM_6,
    VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::Input::XboxController::{
    XINPUT_GAMEPAD_A, XINPUT_GAMEPAD_B, XINPUT_GAMEPAD_DPAD_DOWN, XINPUT_GAMEPAD_DPAD_LEFT,
    XINPUT_GAMEPAD_DPAD_RIGHT, XINPUT_GAMEPAD_DPAD_UP, XINPUT_GAMEPAD_LEFT_SHOULDER,
    XINPUT_GAMEPAD_RIGHT_SHOULDER, XINPUT_GAMEPAD_X, XINPUT_GAMEPAD_Y, XINPUT_STATE, XInputGetState,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CURSORINFO, CURSOR_SHOWING, CallNextHookEx, CreateWindowExW, DefWindowProcW, DispatchMessageW,
    EnumWindows, GetClientRect, GetCursorInfo, GetForegroundWindow, GetWindowThreadProcessId,
    HWND_TOPMOST, IsWindowVisible, LWA_ALPHA, MSG, MSLLHOOKSTRUCT, MsgWaitForMultipleObjects,
    PM_REMOVE, PeekMessageW, QS_ALLINPUT, RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SetLayeredWindowAttributes, SetWindowPos, SetWindowsHookExW, ShowWindow, TranslateMessage,
    UnhookWindowsHookEx, WH_MOUSE_LL, WM_LBUTTONDOWN, WM_MOUSEWHEEL, WM_PAINT, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::settings::{self, Group, Wardrobe};

/// Category filter tabs in the vertical dropdown.
const CAT_COUNT: usize = 5;
const CAT_LABELS: [&str; CAT_COUNT] = ["全部", "推荐", "女性", "男性", "多服装"];

static OPEN: AtomicBool = AtomicBool::new(false);
/// `false` = vertical 312-character dropdown (default on F11); `true` = quick settings toggles.
static SETTINGS_VIEW: AtomicBool = AtomicBool::new(false);
/// Active protagonist tab in dropdown: `0` = Lucia, `1` = Jason.
static ACTIVE_LEAD: AtomicUsize = AtomicUsize::new(0);
/// Category filter index `0..CAT_COUNT`.
static CATEGORY: AtomicUsize = AtomicUsize::new(0);
/// Cursor index inside the filtered dropdown entries.
static PICK_AT: AtomicUsize = AtomicUsize::new(0);
/// Selected row index inside the quick settings view.
static ROW: AtomicUsize = AtomicUsize::new(0);
static OVERLAY: AtomicUsize = AtomicUsize::new(0);

static QUERY: Mutex<String> = Mutex::new(String::new());
static WHEEL: AtomicI32 = AtomicI32::new(0);
static PAD: AtomicBool = AtomicBool::new(false);
static CAPTURE: AtomicBool = AtomicBool::new(false);

/// Panel screen rect & pending mouse click (client coords relative to panel top-left).
static PANEL_X: AtomicI32 = AtomicI32::new(0);
static PANEL_Y: AtomicI32 = AtomicI32::new(0);
static PANEL_H: AtomicI32 = AtomicI32::new(0);
static CLICK_PENDING: AtomicBool = AtomicBool::new(false);
static CLICK_X: AtomicI32 = AtomicI32::new(0);
static CLICK_Y: AtomicI32 = AtomicI32::new(0);

#[allow(dead_code)]
pub fn is_open() -> bool {
    OPEN.load(Relaxed)
}

/// True while the vertical 312-character dropdown is open (suppresses `=` naked key & 1s ini reload).
pub fn picking() -> bool {
    OPEN.load(Relaxed) && !SETTINGS_VIEW.load(Relaxed)
}

pub fn capturing() -> bool {
    OPEN.load(Relaxed) && CAPTURE.load(Relaxed)
}

const WIDTH: i32 = 460;
const HEAD_H: i32 = 46;
const CAT_Y: i32 = HEAD_H + 8;
const CAT_H: i32 = 28;
const SEARCH_Y: i32 = CAT_Y + CAT_H + 8;
const SEARCH_H: i32 = 34;
const LIST_TOP: i32 = SEARCH_Y + SEARCH_H + 8;
const ROW_H: i32 = 32;
const PICK_ROWS: usize = 13;
const OUTFIT_BAR_Y: i32 = LIST_TOP + PICK_ROWS as i32 * ROW_H + 8;
const OUTFIT_BAR_H: i32 = 32;
const FOOT_Y: i32 = OUTFIT_BAR_Y + OUTFIT_BAR_H + 6;
const PICK_HEIGHT: i32 = FOOT_Y + 46;
const MOST_HEIGHT: i32 = 760;

const EDGE: i32 = 14;
const CARD_X: i32 = 10;
const CARD_W: i32 = WIDTH - 2 * CARD_X;
const ITEM_X: i32 = CARD_X + 4;
const ITEM_W: i32 = CARD_W - 8;
const SETTINGS_FOOT_H: i32 = 88;

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

const PAGE: u32 = rgb(18, 18, 22);
const CARD: u32 = rgb(28, 28, 34);
const RAISED: u32 = rgb(44, 44, 52);
const PILL_ACTIVE: u32 = rgb(72, 34, 56);
const HAIR: u32 = rgb(54, 54, 64);
const SHINE: u32 = rgb(68, 68, 80);
const DOTS: u32 = rgb(68, 68, 78);
const TEXT: u32 = rgb(246, 246, 249);
const SECOND: u32 = rgb(186, 186, 198);
const MUTED: u32 = rgb(128, 128, 142);
const ACCENT: u32 = rgb(244, 114, 182);
const GOOD: u32 = rgb(110, 231, 168);
const CAUTION: u32 = rgb(235, 180, 82);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn lead_name(lead: usize) -> &'static str {
    ["露西娅", "杰森"][lead]
}

fn outfits(lead: usize) -> usize {
    let live = crate::wears::looks(lead);
    let known = if live > 0 { live } else { settings::character(lead).looks as usize };
    match known {
        0 => 0,
        n => n + crate::wears::extra_looks(lead),
    }
}

// ---------------------------------------------------------------- Quick Settings View

#[derive(Clone, Copy, PartialEq)]
enum SettingItem {
    Mod,
    Places,
    LuciaWardrobe,
    LuciaClothes,
    JasonWardrobe,
    MenuKey,
}

fn setting_items() -> [SettingItem; 6] {
    [
        SettingItem::Mod,
        SettingItem::Places,
        SettingItem::LuciaWardrobe,
        SettingItem::LuciaClothes,
        SettingItem::JasonWardrobe,
        SettingItem::MenuKey,
    ]
}

fn settings_layout() -> (Vec<(SettingItem, RECT)>, RECT, i32) {
    let items = setting_items();
    let card_top = HEAD_H + 12;
    let mut y = card_top + 6;
    let mut places = Vec::with_capacity(items.len());
    for it in items {
        places.push((
            it,
            RECT {
                left: ITEM_X,
                top: y,
                right: ITEM_X + ITEM_W,
                bottom: y + ROW_H + 4,
            },
        ));
        y += ROW_H + 4;
    }
    y += 6;
    let card = RECT {
        left: CARD_X,
        top: card_top,
        right: CARD_X + CARD_W,
        bottom: y,
    };
    (places, card, y + SETTINGS_FOOT_H)
}

fn setting_text(item: SettingItem) -> (&'static str, String) {
    let on_off = |on: bool| if on { "开".to_string() } else { "关".to_string() };
    match item {
        SettingItem::Mod => ("启用角色替换（总开关）", on_off(!settings::restore())),
        SettingItem::Places => ("互换位置（防同屏重影）", on_off(settings::swap_places())),
        SettingItem::LuciaWardrobe => (
            "露西娅：允许衣橱与商店穿衣",
            on_off(settings::wardrobe(0) != Wardrobe::Off),
        ),
        SettingItem::LuciaClothes => ("露西娅：套用露西娅服装", on_off(settings::lucia_clothes())),
        SettingItem::JasonWardrobe => (
            "杰森：允许衣橱与商店穿衣",
            on_off(settings::wardrobe(1) != Wardrobe::Off),
        ),
        SettingItem::MenuKey => (
            "下拉栏快捷键",
            if CAPTURE.load(Relaxed) {
                "请按下新按键...".into()
            } else {
                settings::menu_key_name()
            },
        ),
    }
}

fn setting_help(item: SettingItem) -> &'static str {
    match item {
        SettingItem::Mod => "关闭后双主角恢复原版外观（卸载 Mod 前请先关闭并存读档）。",
        SettingItem::Places => "开启后过场中遇到该 NPC 时自动替换为主角，避免同屏出现两个相同角色。",
        SettingItem::LuciaWardrobe => "开启后安全屋衣橱/商店的衣物会穿在替换后的女性角色身上；关闭则锁定服装编号。",
        SettingItem::LuciaClothes => "开启后露西娅的剧情/存档套装会保留新角色的脸和身体、仅套用衣物。",
        SettingItem::JasonWardrobe => "开启后安全屋衣橱和商店衣物会穿在杰森替换的角色身上。",
        SettingItem::MenuKey => {
            if CAPTURE.load(Relaxed) {
                "请按下新的快捷键（按 Esc 取消并保持原键）。"
            } else {
                "按 Enter / 左右键修改呼出本下拉栏的快捷键（默认 F11，已避开 F5）。"
            }
        }
    }
}

fn toggle_setting(item: SettingItem) {
    match item {
        SettingItem::Mod => {
            settings::set_restore(!settings::restore());
            crate::log(&format!(
                "menu: mod {}",
                if settings::restore() { "OFF" } else { "ON" }
            ));
        }
        SettingItem::Places => {
            settings::set_swap_places(!settings::swap_places());
            crate::log(&format!(
                "menu: swap places {}",
                if settings::swap_places() { "ON" } else { "OFF" }
            ));
        }
        SettingItem::LuciaWardrobe => {
            let w = if settings::wardrobe(0) == Wardrobe::Off {
                Wardrobe::Auto
            } else {
                Wardrobe::Off
            };
            settings::set_wardrobe(0, w);
        }
        SettingItem::LuciaClothes => {
            settings::set_lucia_clothes(!settings::lucia_clothes());
        }
        SettingItem::JasonWardrobe => {
            let w = if settings::wardrobe(1) == Wardrobe::Off {
                Wardrobe::On
            } else {
                Wardrobe::Off
            };
            settings::set_wardrobe(1, w);
        }
        SettingItem::MenuKey => {
            CAPTURE.store(true, Relaxed);
        }
    }
}

// ---------------------------------------------------------------- Dropdown List Model

#[derive(Clone, Copy, PartialEq)]
enum Line {
    Head(&'static str),
    Entry(usize),
}

fn group_name(lead: usize, group: Group) -> &'static str {
    match group {
        Group::Own => "",
        Group::Main => "主要角色（已验证推荐）",
        Group::Same => ["全部女性角色", "全部男性角色"][lead],
        Group::Unknown => "其他 / 未分类 NPC",
        Group::Other => ["男性角色（露西娅骨架・实验性）", "女性角色（杰森骨架・实验性）"][lead],
    }
}

fn category_matches(lead: usize, idx: usize, cat: usize) -> bool {
    let roster = settings::roster(lead);
    let c = &roster[idx];
    let g = settings::group(lead, idx);
    match cat {
        0 => true,                              // 全部
        1 => idx == 0 || g == Group::Main,      // 推荐
        2 => idx == 0 || c.kind == b'f',        // 女性 (84 经实测女性角色 + 女主)
        3 => idx == 0 || c.kind == b'm',        // 男性 (228 经实测男性角色 + 男主)
        4 => idx == 0 || c.looks >= 10,         // 多服装 (≥10 套预设服装的高配剧情角色)
        _ => true,
    }
}

fn lines(lead: usize, cat: usize, typed: &str) -> Vec<Line> {
    let roster = settings::roster(lead);
    let q = typed.to_lowercase();
    let mut out = Vec::new();
    let found: Vec<usize> = if q.is_empty() {
        (0..roster.len())
            .filter(|&i| category_matches(lead, i, cat))
            .collect()
    } else {
        // When user types a search query, search across ALL 312 characters so nothing is hidden.
        let (mut begins, mut holds) = (Vec::new(), Vec::new());
        for (i, c) in roster.iter().enumerate() {
            let name = c.name.to_lowercase();
            if name.split(' ').any(|word| word.starts_with(&q)) {
                begins.push(i);
            } else if name.contains(&q) || c.id.contains(&q) {
                holds.push(i);
            }
        }
        begins.extend(holds);
        begins
    };
    if q.is_empty() {
        out.push(Line::Entry(0));
        if cat == 0 {
            let recent: Vec<usize> = settings::recent(lead);
            if !recent.is_empty() {
                out.push(Line::Head("最近使用"));
                out.extend(recent.into_iter().map(Line::Entry));
            }
        }
    } else if found.contains(&0) {
        out.push(Line::Entry(0));
    }
    if q.is_empty() && cat == 4 {
        // In the "多服装" tab, sort by outfit count descending (same-gender first, then cross-gender).
        let mut same: Vec<usize> = found
            .iter()
            .copied()
            .filter(|&i| i != 0 && !settings::other_kind(lead, i))
            .collect();
        same.sort_by(|&a, &b| roster[b].looks.cmp(&roster[a].looks).then_with(|| roster[a].name.cmp(roster[b].name)));
        if !same.is_empty() {
            out.push(Line::Head(["同性别・高配多服装 (≥10套)", "同性别・高配多服装 (≥10套)"][lead]));
            out.extend(same.into_iter().map(Line::Entry));
        }
        let mut cross: Vec<usize> = found
            .iter()
            .copied()
            .filter(|&i| i != 0 && settings::other_kind(lead, i))
            .collect();
        cross.sort_by(|&a, &b| roster[b].looks.cmp(&roster[a].looks).then_with(|| roster[a].name.cmp(roster[b].name)));
        if !cross.is_empty() {
            out.push(Line::Head("跨性别・高配多服装 (≥10套)"));
            out.extend(cross.into_iter().map(Line::Entry));
        }
        return out;
    }
    for group in [Group::Main, Group::Same, Group::Unknown, Group::Other] {
        let of: Vec<usize> = found
            .iter()
            .copied()
            .filter(|&i| i != 0 && settings::group(lead, i) == group)
            .collect();
        if !of.is_empty() {
            out.push(Line::Head(group_name(lead, group)));
            out.extend(of.into_iter().map(Line::Entry));
        }
    }
    out
}

fn entries(lines: &[Line]) -> Vec<(usize, usize)> {
    lines
        .iter()
        .enumerate()
        .filter_map(|(n, l)| if let Line::Entry(i) = l { Some((n, *i)) } else { None })
        .collect()
}

fn query() -> String {
    QUERY.lock().map(|q| q.clone()).unwrap_or_default()
}

fn height() -> i32 {
    if SETTINGS_VIEW.load(Relaxed) {
        settings_layout().2.min(MOST_HEIGHT)
    } else {
        PICK_HEIGHT
    }
}

fn open_dropdown() {
    let lead = crate::wears::active_lead().unwrap_or_else(|| ACTIVE_LEAD.load(Relaxed).min(1));
    ACTIVE_LEAD.store(lead, Relaxed);
    SETTINGS_VIEW.store(false, Relaxed);
    CATEGORY.store(0, Relaxed);
    if let Ok(mut q) = QUERY.lock() {
        q.clear();
    }
    let cur = settings::character_index(lead);
    let all = lines(lead, 0, "");
    let at = entries(&all).iter().position(|e| e.1 == cur).unwrap_or(0);
    PICK_AT.store(at, Relaxed);
    WHEEL.store(0, Relaxed);
    OPEN.store(true, Relaxed);
}

fn switch_lead(new_lead: usize) {
    let old_lead = ACTIVE_LEAD.load(Relaxed);
    if new_lead == old_lead {
        return;
    }
    ACTIVE_LEAD.store(new_lead, Relaxed);
    if let Ok(mut q) = QUERY.lock() {
        q.clear();
    }
    let cur = settings::character_index(new_lead);
    let cat = CATEGORY.load(Relaxed);
    let all = lines(new_lead, cat, "");
    let at = entries(&all).iter().position(|e| e.1 == cur).unwrap_or(0);
    PICK_AT.store(at, Relaxed);
}

fn confirm_character(lead: usize, char_idx: usize) {
    settings::set_character(lead, char_idx);
    crate::log(&format!(
        "menu: {} plays as {} (confirmed from dropdown)",
        lead_name(lead),
        settings::character(lead).name
    ));
}

fn step_outfit(lead: usize, delta: i32) {
    if settings::character(lead).key == 0 {
        return;
    }
    let n = match outfits(lead) {
        0 => 16,
        n => n as i32,
    };
    let next = (settings::look(lead) as i32 + delta).rem_euclid(n) as usize;
    settings::set_look(lead, next);
}

// ---------------------------------------------------------------- Hit Rects for Mouse Clicks

fn header_rects() -> (RECT, RECT, RECT, RECT) {
    let lucia = RECT { left: 12, top: 9, right: 112, bottom: 37 };
    let jason = RECT { left: 118, top: 9, right: 218, bottom: 37 };
    let settings_btn = RECT { left: WIDTH - 144, top: 9, right: WIDTH - 82, bottom: 37 };
    let close_btn = RECT { left: WIDTH - 76, top: 9, right: WIDTH - 12, bottom: 37 };
    (lucia, jason, settings_btn, close_btn)
}

fn cat_rect(i: usize) -> RECT {
    let total_w = WIDTH - 24;
    let gap = 6;
    let w = (total_w - gap * (CAT_COUNT as i32 - 1)) / CAT_COUNT as i32;
    let left = 12 + i as i32 * (w + gap);
    RECT {
        left,
        top: CAT_Y,
        right: left + w,
        bottom: CAT_Y + CAT_H,
    }
}

fn outfit_bar_rects() -> (RECT, RECT, RECT) {
    let bar = RECT {
        left: 12,
        top: OUTFIT_BAR_Y,
        right: WIDTH - 12,
        bottom: OUTFIT_BAR_Y + OUTFIT_BAR_H,
    };
    let prev = RECT {
        left: WIDTH - 140,
        top: OUTFIT_BAR_Y + 3,
        right: WIDTH - 108,
        bottom: OUTFIT_BAR_Y + OUTFIT_BAR_H - 3,
    };
    let next = RECT {
        left: WIDTH - 48,
        top: OUTFIT_BAR_Y + 3,
        right: WIDTH - 16,
        bottom: OUTFIT_BAR_Y + OUTFIT_BAR_H - 3,
    };
    (bar, prev, next)
}

fn pt_in(r: RECT, x: i32, y: i32) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

// ---------------------------------------------------------------- GDI Drawing

#[derive(Clone, Copy, PartialEq)]
enum At {
    Left,
    Right,
    Middle,
}

struct Draw {
    dc: HDC,
    title: *mut core::ffi::c_void,
    normal: *mut core::ffi::c_void,
    note: *mut core::ffi::c_void,
    small: *mut core::ffi::c_void,
    key: *mut core::ffi::c_void,
}

impl Draw {
    fn fill(&self, r: RECT, color: u32) {
        unsafe {
            let b = CreateSolidBrush(color);
            FillRect(self.dc, &r, b);
            DeleteObject(b);
        }
    }

    fn round(&self, r: RECT, radius: i32, color: u32, edge: Option<u32>) {
        unsafe {
            let (brush, pen) = (
                CreateSolidBrush(color),
                CreatePen(PS_SOLID, 1, edge.unwrap_or(color)),
            );
            let (b0, p0) = (SelectObject(self.dc, brush), SelectObject(self.dc, pen));
            RoundRect(self.dc, r.left, r.top, r.right, r.bottom, radius * 2, radius * 2);
            SelectObject(self.dc, b0);
            SelectObject(self.dc, p0);
            DeleteObject(brush);
            DeleteObject(pen);
        }
    }

    fn size(&self, s: &str, font: *mut core::ffi::c_void) -> (i32, i32) {
        let w = wide(s);
        let mut size = SIZE { cx: 0, cy: 0 };
        unsafe {
            SelectObject(self.dc, font);
            GetTextExtentPoint32W(self.dc, w.as_ptr(), w.len() as i32, &mut size);
        }
        (size.cx, size.cy)
    }

    fn text(&self, r: RECT, at: At, s: &str, color: u32, font: *mut core::ffi::c_void) -> i32 {
        let (cx, cy) = self.size(s, font);
        let x = match at {
            At::Left => r.left,
            At::Right => r.right - cx,
            At::Middle => r.left + (r.right - r.left - cx) / 2,
        };
        let w = wide(s);
        unsafe {
            SetTextColor(self.dc, color);
            TextOutW(self.dc, x, r.top + (r.bottom - r.top - cy) / 2, w.as_ptr(), w.len() as i32);
        }
        cx
    }

    fn chosen(&self, r: RECT) {
        self.round(r, 5, RAISED, None);
        self.fill(
            RECT {
                left: r.left + 3,
                top: r.top,
                right: r.right - 3,
                bottom: r.top + 1,
            },
            SHINE,
        );
        let mid = (r.top + r.bottom) / 2;
        self.fill(
            RECT {
                left: r.left,
                top: mid - 8,
                right: r.left + 3,
                bottom: mid + 8,
            },
            ACCENT,
        );
    }

    fn pill(&self, r: RECT, label: &str, active: bool) {
        let (bg, edge, fg) = if active {
            (PILL_ACTIVE, Some(ACCENT), TEXT)
        } else {
            (CARD, Some(HAIR), SECOND)
        };
        self.round(r, 6, bg, edge);
        self.text(r, At::Middle, label, fg, self.small);
    }

    fn key_width(&self, label: &str) -> i32 {
        (self.size(label, self.key).0 + 10).max(20)
    }

    fn keycap(&self, x: i32, y: i32, label: &str) -> i32 {
        let w = self.key_width(label);
        let r = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + 19,
        };
        self.round(r, 4, RAISED, Some(HAIR));
        self.text(r, At::Middle, label, SECOND, self.key);
        x + w
    }

    fn hint(&self, x: i32, y: i32, keys: &[&str], what: &str) -> i32 {
        let mut x = x;
        for (n, key) in keys.iter().enumerate() {
            x = self.keycap(x + if n == 0 { 0 } else { 2 }, y, key);
        }
        x += 5;
        x + self.text(
            RECT {
                left: x,
                top: y,
                right: WIDTH,
                bottom: y + 19,
            },
            At::Left,
            what,
            MUTED,
            self.small,
        ) + 10
    }

    fn row(&self, r: RECT, name: &str, value: &str, here: bool) {
        if here {
            self.chosen(r);
        }
        let inner = RECT {
            left: r.left + 12,
            top: r.top,
            right: r.right - 12,
            bottom: r.bottom,
        };
        let left = inner.left
            + self.text(inner, At::Left, name, if here { TEXT } else { SECOND }, self.normal);
        let mut right = inner.right;
        if here {
            right -= self.text(RECT { right, ..inner }, At::Right, "\u{203A}", MUTED, self.normal) + 6;
        }
        right -= self.text(
            RECT { right, ..inner },
            At::Right,
            value,
            if here { TEXT } else { SECOND },
            self.normal,
        );
        if here {
            right -= self.text(
                RECT {
                    right: right - 6,
                    ..inner
                },
                At::Right,
                "\u{2039}",
                MUTED,
                self.normal,
            ) + 6;
        }
        let y = (r.top + r.bottom) / 2 + 4;
        let mut x = left + 10;
        while x < right - 10 {
            unsafe { SetPixelV(self.dc, x, y, DOTS) };
            x += 3;
        }
    }

    fn wrap_two(&self, text: &str, max_w: i32, font: *mut core::ffi::c_void) -> (String, String) {
        let mut first = String::new();
        let mut second = String::new();
        for ch in text.chars() {
            if second.is_empty() {
                let mut cand = first.clone();
                cand.push(ch);
                if self.size(&cand, font).0 <= max_w {
                    first = cand;
                    continue;
                }
            }
            second.push(ch);
        }
        (first, second)
    }
}

unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
    let screen = unsafe { BeginPaint(hwnd, &mut ps) };
    let dc = unsafe { CreateCompatibleDC(screen) };
    let picture = unsafe { CreateCompatibleBitmap(screen, WIDTH, MOST_HEIGHT) };
    let before = unsafe { SelectObject(dc, picture) };
    let font = |face: &str, size: i32, weight: i32| {
        let face = wide(&format!("{face}\0"));
        unsafe { CreateFontW(-size, 0, 0, 0, weight, 0, 0, 0, 0, 0, 0, 5, 0, face.as_ptr()) }
    };
    let d = Draw {
        dc,
        title: font("Microsoft YaHei UI", 14, 600),
        normal: font("Microsoft YaHei UI", 14, 400),
        note: font("Microsoft YaHei UI", 13, 400),
        small: font("Microsoft YaHei UI", 12, 400),
        key: font("Microsoft YaHei UI", 11, 400),
    };
    unsafe { SetBkMode(dc, TRANSPARENT as i32) };

    let pad = PAD.load(Relaxed);
    let h = height();
    d.fill(RECT { left: 0, top: 0, right: WIDTH, bottom: MOST_HEIGHT }, PAGE);
    d.round(RECT { left: 0, top: 0, right: WIDTH, bottom: h }, 14, PAGE, Some(HAIR));
    d.fill(RECT { left: 1, top: HEAD_H - 1, right: WIDTH - 1, bottom: HEAD_H }, HAIR);

    // Header: [露西娅] [杰森]   [设置] [F11关闭]
    let (r_lucia, r_jason, r_set, r_close) = header_rects();
    let lead = ACTIVE_LEAD.load(Relaxed).min(1);
    let in_settings = SETTINGS_VIEW.load(Relaxed);
    let active_in_game = crate::wears::active_lead();
    let lucia_lbl = if active_in_game == Some(0) { "露西娅 ●" } else { "露西娅" };
    let jason_lbl = if active_in_game == Some(1) { "杰森 ●" } else { "杰森" };
    d.pill(r_lucia, lucia_lbl, !in_settings && lead == 0);
    d.pill(r_jason, jason_lbl, !in_settings && lead == 1);
    d.pill(r_set, if in_settings { "返回列表" } else { "设置 F2" }, in_settings);
    let close_lbl = if pad { "B 关闭" } else { "F11 关" };
    d.pill(r_close, close_lbl, false);

    if in_settings {
        let (places, card, _) = settings_layout();
        d.round(card, 8, CARD, None);
        let at = ROW.load(Relaxed).min(places.len() - 1);
        for (n, (item, r)) in places.iter().enumerate() {
            let (name, value) = setting_text(*item);
            d.row(*r, name, &value, n == at);
        }
        let top = card.bottom + 12;
        let help = setting_help(places[at].0);
        let (first, second) = d.wrap_two(help, WIDTH - 2 * EDGE, d.note);
        d.text(
            RECT { left: EDGE, top, right: WIDTH - EDGE, bottom: top + 19 },
            At::Left,
            &first,
            SECOND,
            d.note,
        );
        if !second.is_empty() {
            d.text(
                RECT { left: EDGE, top: top + 19, right: WIDTH - EDGE, bottom: top + 38 },
                At::Left,
                &second,
                SECOND,
                d.note,
            );
        }
        let y = top + 46;
        let mut x = EDGE;
        x = d.hint(x, y, &["\u{2191}", "\u{2193}"], "移动");
        x = d.hint(x, y, &["Enter"], "开关");
        d.hint(x, y, &["F2"], "返回角色下拉栏");
    } else {
        // Category filter pills
        let cat = CATEGORY.load(Relaxed).min(CAT_COUNT - 1);
        for i in 0..CAT_COUNT {
            d.pill(cat_rect(i), CAT_LABELS[i], i == cat);
        }

        // Search box
        let typed = query();
        let roster = settings::roster(lead);
        let all = lines(lead, cat, &typed);
        let list = entries(&all);
        let at = PICK_AT.load(Relaxed).min(list.len().saturating_sub(1));

        let search = RECT {
            left: 12,
            top: SEARCH_Y,
            right: WIDTH - 12,
            bottom: SEARCH_Y + SEARCH_H,
        };
        d.round(search, 7, RAISED, Some(HAIR));
        let inner = RECT {
            left: search.left + 10,
            top: search.top,
            right: search.right - 10,
            bottom: search.bottom,
        };
        let caret = inner.left
            + if typed.is_empty() {
                0
            } else {
                d.text(inner, At::Left, &typed, TEXT, d.normal) + 1
            };
        d.fill(
            RECT { left: caret, top: search.top + 8, right: caret + 1, bottom: search.bottom - 8 },
            ACCENT,
        );
        if typed.is_empty() {
            let ph = if settings::restore() {
                "⚠ 角色替换总开关已关闭（按 F2 开启）"
            } else {
                "输入英文名/ID 实时筛选全部 312 角色..."
            };
            d.text(
                RECT { left: caret + 4, ..inner },
                At::Left,
                ph,
                if settings::restore() { CAUTION } else { MUTED },
                d.small,
            );
        }
        let count_str = format!("{} 项", list.len());
        d.text(inner, At::Right, &count_str, MUTED, d.small);

        // Scrollable vertical dropdown list
        let list_box = RECT {
            left: 12,
            top: LIST_TOP - 2,
            right: WIDTH - 12,
            bottom: LIST_TOP + PICK_ROWS as i32 * ROW_H + 2,
        };
        d.round(list_box, 8, CARD, Some(HAIR));

        let here = list.get(at).map_or(0, |e| e.0);
        let first = here
            .saturating_sub(PICK_ROWS / 2)
            .min(all.len().saturating_sub(PICK_ROWS));
        let cur_idx = settings::character_index(lead);

        for (n, line) in all.iter().enumerate().skip(first).take(PICK_ROWS) {
            let y = LIST_TOP + (n - first) as i32 * ROW_H;
            let r = RECT {
                left: 16,
                top: y,
                right: WIDTH - 22,
                bottom: y + ROW_H,
            };
            let row_in = RECT {
                left: r.left + 10,
                top: r.top,
                right: r.right - 10,
                bottom: r.bottom,
            };
            match line {
                Line::Head(name) => {
                    d.text(RECT { top: r.top + 6, ..row_in }, At::Left, name, MUTED, d.small);
                }
                Line::Entry(i) => {
                    let is_here = n == here && !list.is_empty();
                    if is_here {
                        d.chosen(r);
                    }
                    let name = if *i == 0 {
                        ["露西娅（原主角）", "杰森（原主角）"][lead]
                    } else {
                        roster[*i].name
                    };
                    d.text(
                        row_in,
                        At::Left,
                        name,
                        if is_here { TEXT } else { SECOND },
                        d.normal,
                    );
                    let look_n = roster[*i].looks;
                    let (meta, meta_color) = if *i == cur_idx {
                        let s = if look_n > 0 {
                            format!("✓ 当前 · {look_n}套")
                        } else {
                            "✓ 当前使用".to_string()
                        };
                        (s, GOOD)
                    } else if settings::other_kind(lead, *i) {
                        let s = if look_n > 0 {
                            format!("跨性别 · {look_n}套")
                        } else {
                            "跨性别".to_string()
                        };
                        (s, CAUTION)
                    } else if look_n > 0 {
                        (format!("{look_n}套"), MUTED)
                    } else {
                        (String::new(), MUTED)
                    };
                    if !meta.is_empty() {
                        d.text(row_in, At::Right, &meta, meta_color, d.small);
                    }
                }
            }
        }
        if list.is_empty() {
            d.text(
                RECT { left: 26, top: LIST_TOP + 8, right: WIDTH - 24, bottom: LIST_TOP + 36 },
                At::Left,
                "未找到匹配角色",
                SECOND,
                d.normal,
            );
        }

        // Scrollbar
        if all.len() > PICK_ROWS {
            let (top, bottom) = (LIST_TOP + 4, LIST_TOP + PICK_ROWS as i32 * ROW_H - 4);
            d.round(RECT { left: WIDTH - 18, top, right: WIDTH - 14, bottom }, 2, PAGE, None);
            let span = bottom - top;
            let size = (span * PICK_ROWS as i32 / all.len() as i32).max(18);
            let offset = (span - size) * first as i32 / (all.len() - PICK_ROWS) as i32;
            d.round(
                RECT {
                    left: WIDTH - 18,
                    top: top + offset,
                    right: WIDTH - 14,
                    bottom: top + offset + size,
                },
                2,
                ACCENT,
                None,
            );
        }

        // Outfit preview strip (`[` / `]` or click `<` `>`)
        let (bar, r_prev, r_next) = outfit_bar_rects();
        d.round(bar, 7, CARD, Some(HAIR));
        let cur_char = settings::character(lead);
        let status_warn = match crate::wears::status(lead) {
            crate::wears::NO_LOOKS if cur_char.key != 0 => "（无服装数据）",
            crate::wears::NOT_FOUND if cur_char.key != 0 => "（未找到模型）",
            _ => "",
        };
        let outfit_label = if cur_char.key == 0 {
            format!("当前角色：{}", ["露西娅（原主角）", "杰森（原主角）"][lead])
        } else if !status_warn.is_empty() {
            format!("{} {status_warn}", cur_char.name)
        } else {
            let own = crate::wears::looks(lead);
            let tot = outfits(lead);
            let lk = settings::look(lead);
            let lk_str = if tot == 0 {
                format!("服装 #{lk}")
            } else if lk >= own {
                "基础皮肤（裸）".to_string()
            } else {
                format!("服装 {lk}/{}", tot - 1)
            };
            format!("{} · {lk_str}", cur_char.name)
        };
        d.text(
            RECT { left: bar.left + 10, right: r_prev.left - 6, ..bar },
            At::Left,
            &outfit_label,
            if status_warn.is_empty() { TEXT } else { CAUTION },
            d.small,
        );
        d.round(r_prev, 5, RAISED, Some(HAIR));
        d.text(r_prev, At::Middle, "[", SECOND, d.small);
        d.text(
            RECT { left: r_prev.right, right: r_next.left, ..bar },
            At::Middle,
            "换装",
            MUTED,
            d.small,
        );
        d.round(r_next, 5, RAISED, Some(HAIR));
        d.text(r_next, At::Middle, "]", SECOND, d.small);

        // Footer key hints (2 compact lines)
        let y1 = FOOT_Y;
        let y2 = FOOT_Y + 22;
        if pad {
            let mut x = EDGE;
            x = d.hint(x, y1, &["十字键"], "选人/分类");
            x = d.hint(x, y1, &["LB", "RB"], "切主角");
            d.hint(x, y1, &["A"], "确认切换");
            let mut x2 = EDGE;
            x2 = d.hint(x2, y2, &["X", "Y"], "换服装");
            d.hint(x2, y2, &["B"], "关闭");
        } else {
            let mut x = EDGE;
            x = d.hint(x, y1, &["\u{2191}", "\u{2193}", "滚轮"], "滚动");
            x = d.hint(x, y1, &["\u{2190}", "\u{2192}"], "分类");
            x = d.hint(x, y1, &["Tab"], "切主角");
            d.hint(x, y1, &["Enter"], "切换");
            let mut x2 = EDGE;
            x2 = d.hint(x2, y2, &["A\u{2013}Z"], "搜索");
            x2 = d.hint(x2, y2, &["[", "]"], "换服装");
            d.hint(x2, y2, &["Esc"], "关闭");
        }
    }

    unsafe {
        for f in [d.title, d.normal, d.note, d.small, d.key] {
            DeleteObject(f);
        }
        BitBlt(screen, 0, 0, WIDTH, MOST_HEIGHT, dc, 0, 0, SRCCOPY);
        SelectObject(dc, before);
        DeleteObject(picture);
        DeleteDC(dc);
        EndPaint(hwnd, &ps);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_PAINT {
        unsafe { paint(hwnd) };
        return 0;
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn cursor_visible() -> bool {
    let mut ci: CURSORINFO = unsafe { std::mem::zeroed() };
    ci.cbSize = std::mem::size_of::<CURSORINFO>() as u32;
    unsafe { GetCursorInfo(&mut ci) != 0 && (ci.flags & CURSOR_SHOWING) != 0 }
}

unsafe extern "system" fn mouse_seen(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && OPEN.load(Relaxed) && foreground_is_ours() {
        let info = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
        let msg = wparam as u32;
        if msg == WM_MOUSEWHEEL && !SETTINGS_VIEW.load(Relaxed) {
            WHEEL.fetch_add(i32::from((info.mouseData >> 16) as i16), Relaxed);
            return 1;
        }
        if msg == WM_LBUTTONDOWN && cursor_visible() {
            let px = PANEL_X.load(Relaxed);
            let py = PANEL_Y.load(Relaxed);
            let ph = PANEL_H.load(Relaxed);
            let lx = info.pt.x - px;
            let ly = info.pt.y - py;
            if lx >= 0 && lx <= WIDTH && ly >= 0 && ly <= ph {
                CLICK_X.store(lx, Relaxed);
                CLICK_Y.store(ly, Relaxed);
                CLICK_PENDING.store(true, Relaxed);
                return 1;
            }
        }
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
    let class = wide("ViCharSwapMenu\0");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: unsafe { GetModuleHandleW(std::ptr::null()) },
        lpszClassName: class.as_ptr(),
        ..unsafe { std::mem::zeroed() }
    };
    unsafe { RegisterClassW(&wc) };
    let title = wide("VI Character Swap\0");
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
    unsafe { SetLayeredWindowAttributes(hwnd, 0, 240, LWA_ALPHA) };
    crate::log(&format!(
        "menu ready: {} (or RB + D-pad Right on Xbox pad) opens the 312-character vertical dropdown",
        settings::menu_key_name()
    ));

    let mut keys_before = [false; 6];
    let mut cap_before = [false; 256];
    let mut cap_armed = false;
    // Extra keys: 0=Esc, 1=Back, 2=PgUp, 3=PgDn, 4=Space, 5=Tab, 6=F2, 7=[, 8=], 9..=A-Z 0-9
    let mut more: Vec<u16> = vec![
        VK_ESCAPE, VK_BACK, VK_PRIOR, VK_NEXT, VK_SPACE, VK_TAB, VK_F2, VK_OEM_4, VK_OEM_6,
    ];
    more.extend(0x41u16..=0x5A);
    more.extend(0x30u16..=0x39);
    let mut more_before = vec![false; more.len()];
    let mut held: [u32; 2] = [0, 0];
    let mut pad_before: u16 = 0;
    let mut shown = false;
    let mut frame = 0u64;
    let mut mouse_hook: *mut core::ffi::c_void = std::ptr::null_mut();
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
        if !settings::overlay_enabled() {
            OPEN.store(false, Relaxed);
            if !mouse_hook.is_null() {
                unsafe { UnhookWindowsHookEx(mouse_hook) };
                mouse_hook = std::ptr::null_mut();
            }
            if shown {
                unsafe { ShowWindow(hwnd, SW_HIDE) };
                shown = false;
            }
            unsafe { MsgWaitForMultipleObjects(0, std::ptr::null(), 0, 50, QS_ALLINPUT) };
            continue;
        }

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

        let up_down = [
            unsafe { GetAsyncKeyState(i32::from(VK_UP)) } as u16 & 0x8000 != 0
                || pad & XINPUT_GAMEPAD_DPAD_UP != 0,
            unsafe { GetAsyncKeyState(i32::from(VK_DOWN)) } as u16 & 0x8000 != 0
                || pad & XINPUT_GAMEPAD_DPAD_DOWN != 0,
        ];
        let mut again = [false; 2];
        for i in 0..2 {
            held[i] = if front && up_down[i] { held[i] + 1 } else { 0 };
            again[i] = held[i] > 18 && held[i] % 3 == 0;
        }

        let pad_toggle = front
            && pad & XINPUT_GAMEPAD_RIGHT_SHOULDER != 0
            && pad_new & XINPUT_GAMEPAD_DPAD_RIGHT != 0;
        let key_is_typing = picking() && more[9..].contains(&settings::menu_key());
        let toggle = (pressed[0] && !key_is_typing) || pad_toggle;
        let mut dirty = false;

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
            if OPEN.load(Relaxed) {
                OPEN.store(false, Relaxed);
            } else {
                open_dropdown();
            }
            dirty = true;
        } else if OPEN.load(Relaxed) {
            // Handle pending mouse click inside panel
            if CLICK_PENDING.swap(false, Relaxed) {
                let cx = CLICK_X.load(Relaxed);
                let cy = CLICK_Y.load(Relaxed);
                let (r_lucia, r_jason, r_set, r_close) = header_rects();
                if pt_in(r_close, cx, cy) {
                    OPEN.store(false, Relaxed);
                    dirty = true;
                } else if pt_in(r_set, cx, cy) {
                    let next = !SETTINGS_VIEW.load(Relaxed);
                    SETTINGS_VIEW.store(next, Relaxed);
                    dirty = true;
                } else if pt_in(r_lucia, cx, cy) {
                    SETTINGS_VIEW.store(false, Relaxed);
                    switch_lead(0);
                    dirty = true;
                } else if pt_in(r_jason, cx, cy) {
                    SETTINGS_VIEW.store(false, Relaxed);
                    switch_lead(1);
                    dirty = true;
                } else if SETTINGS_VIEW.load(Relaxed) {
                    let (places, _, _) = settings_layout();
                    for (idx, (item, r)) in places.iter().enumerate() {
                        if pt_in(*r, cx, cy) {
                            ROW.store(idx, Relaxed);
                            toggle_setting(*item);
                            dirty = true;
                            break;
                        }
                    }
                } else {
                    let lead = ACTIVE_LEAD.load(Relaxed).min(1);
                    // Category pills
                    let mut handled = false;
                    for i in 0..CAT_COUNT {
                        if pt_in(cat_rect(i), cx, cy) {
                            CATEGORY.store(i, Relaxed);
                            PICK_AT.store(0, Relaxed);
                            dirty = true;
                            handled = true;
                            break;
                        }
                    }
                    // Outfit prev/next buttons
                    if !handled {
                        let (_, r_prev, r_next) = outfit_bar_rects();
                        if pt_in(r_prev, cx, cy) {
                            step_outfit(lead, -1);
                            dirty = true;
                            handled = true;
                        } else if pt_in(r_next, cx, cy) {
                            step_outfit(lead, 1);
                            dirty = true;
                            handled = true;
                        }
                    }
                    // Character rows inside the dropdown list
                    if !handled && cy >= LIST_TOP && cy < LIST_TOP + PICK_ROWS as i32 * ROW_H {
                        let vis_row = ((cy - LIST_TOP) / ROW_H) as usize;
                        let cat = CATEGORY.load(Relaxed).min(CAT_COUNT - 1);
                        let typed = query();
                        let all = lines(lead, cat, &typed);
                        let list = entries(&all);
                        let at = PICK_AT.load(Relaxed).min(list.len().saturating_sub(1));
                        let here = list.get(at).map_or(0, |e| e.0);
                        let first = here
                            .saturating_sub(PICK_ROWS / 2)
                            .min(all.len().saturating_sub(PICK_ROWS));
                        if let Some(Line::Entry(char_idx)) = all.get(first + vis_row) {
                            if let Some(pos) = list.iter().position(|e| e.0 == first + vis_row) {
                                PICK_AT.store(pos, Relaxed);
                            }
                            confirm_character(lead, *char_idx);
                            dirty = true;
                        }
                    }
                }
            }

            if OPEN.load(Relaxed) && more_pressed[6] {
                // F2 toggles Quick Settings view
                let next = !SETTINGS_VIEW.load(Relaxed);
                SETTINGS_VIEW.store(next, Relaxed);
                dirty = true;
            } else if OPEN.load(Relaxed) && SETTINGS_VIEW.load(Relaxed) {
                let items = setting_items();
                let row = ROW.load(Relaxed).min(items.len() - 1);
                if pressed[1] || pad_on(XINPUT_GAMEPAD_DPAD_UP) || again[0] {
                    ROW.store((row + items.len() - 1) % items.len(), Relaxed);
                    dirty = true;
                }
                if pressed[2] || pad_on(XINPUT_GAMEPAD_DPAD_DOWN) || again[1] {
                    ROW.store((row + 1) % items.len(), Relaxed);
                    dirty = true;
                }
                if pressed[3]
                    || pressed[4]
                    || pressed[5]
                    || pad_on(XINPUT_GAMEPAD_A)
                    || pad_on(XINPUT_GAMEPAD_DPAD_LEFT)
                    || pad_on(XINPUT_GAMEPAD_DPAD_RIGHT)
                {
                    toggle_setting(items[row]);
                    dirty = true;
                }
                if more_pressed[0] || pad_on(XINPUT_GAMEPAD_B) {
                    SETTINGS_VIEW.store(false, Relaxed);
                    dirty = true;
                }
            } else if OPEN.load(Relaxed) {
                // Vertical 312-character dropdown input handling
                let mut lead = ACTIVE_LEAD.load(Relaxed).min(1);
                if more_pressed[5]
                    || pad_on(XINPUT_GAMEPAD_LEFT_SHOULDER)
                    || (pad_on(XINPUT_GAMEPAD_RIGHT_SHOULDER) && !pad_toggle)
                {
                    switch_lead(1 - lead);
                    lead = ACTIVE_LEAD.load(Relaxed).min(1);
                    dirty = true;
                }

                // Category filter cycling (`←` / `→`)
                let mut cat = CATEGORY.load(Relaxed).min(CAT_COUNT - 1);
                if pressed[3] || pad_on(XINPUT_GAMEPAD_DPAD_LEFT) {
                    cat = (cat + CAT_COUNT - 1) % CAT_COUNT;
                    CATEGORY.store(cat, Relaxed);
                    PICK_AT.store(0, Relaxed);
                    dirty = true;
                }
                if pressed[4] || pad_on(XINPUT_GAMEPAD_DPAD_RIGHT) {
                    cat = (cat + 1) % CAT_COUNT;
                    CATEGORY.store(cat, Relaxed);
                    PICK_AT.store(0, Relaxed);
                    dirty = true;
                }

                // Outfit cycling (`[` / `]` or Xbox `X` / `Y`)
                if more_pressed[7] || pad_on(XINPUT_GAMEPAD_X) {
                    step_outfit(lead, -1);
                    dirty = true;
                }
                if more_pressed[8] || pad_on(XINPUT_GAMEPAD_Y) {
                    step_outfit(lead, 1);
                    dirty = true;
                }

                // Search typing
                let mut typed = query();
                let before = typed.clone();
                if more_pressed[1] {
                    typed.pop();
                }
                if more_pressed[4] && !typed.is_empty() && typed.len() < 24 {
                    typed.push(' ');
                }
                for (i, vk) in more.iter().enumerate().skip(9) {
                    if more_pressed[i] && typed.len() < 24 {
                        typed.push((*vk as u8 as char).to_ascii_lowercase());
                    }
                }
                if typed != before {
                    if let Ok(mut q) = QUERY.lock() {
                        q.clone_from(&typed);
                    }
                    PICK_AT.store(0, Relaxed);
                    dirty = true;
                }

                let all = lines(lead, cat, &typed);
                let list = entries(&all);
                let last = list.len().saturating_sub(1);
                let at = PICK_AT.load(Relaxed).min(last);
                let mut to = at as i64;
                if pressed[1] || pad_on(XINPUT_GAMEPAD_DPAD_UP) || again[0] {
                    to -= 1;
                }
                if pressed[2] || pad_on(XINPUT_GAMEPAD_DPAD_DOWN) || again[1] {
                    to += 1;
                }
                let page = PICK_ROWS as i64 - 2;
                if more_pressed[2] {
                    to -= page;
                }
                if more_pressed[3] {
                    to += page;
                }
                let turned = WHEEL.swap(0, Relaxed);
                to -= i64::from(turned / 40);
                WHEEL.fetch_add(turned % 40, Relaxed);

                let to = to.clamp(0, last as i64) as usize;
                if to != at {
                    PICK_AT.store(to, Relaxed);
                    dirty = true;
                }

                // Enter / A: confirm & apply character switch
                if pressed[5] || pad_on(XINPUT_GAMEPAD_A) {
                    if let Some(&(_, char_idx)) = list.get(to) {
                        confirm_character(lead, char_idx);
                    }
                    dirty = true;
                } else if more_pressed[0] || pad_on(XINPUT_GAMEPAD_B) {
                    // Esc / B: close dropdown cleanly
                    OPEN.store(false, Relaxed);
                    dirty = true;
                }
            }
        }

        if OPEN.load(Relaxed) && mouse_hook.is_null() {
            mouse_hook = unsafe {
                SetWindowsHookExW(
                    WH_MOUSE_LL,
                    Some(mouse_seen),
                    GetModuleHandleW(std::ptr::null()),
                    0,
                )
            };
        } else if !OPEN.load(Relaxed) && !mouse_hook.is_null() {
            unsafe { UnhookWindowsHookEx(mouse_hook) };
            mouse_hook = std::ptr::null_mut();
        }

        let want = OPEN.load(Relaxed) && front;
        if want {
            let game = game_window();
            let mut p = POINT { x: 18, y: 18 };
            if !game.is_null() {
                unsafe { ClientToScreen(game, &mut p) };
            }
            let h = height();
            PANEL_X.store(p.x, Relaxed);
            PANEL_Y.store(p.y, Relaxed);
            PANEL_H.store(h, Relaxed);
            if h != cut_for {
                unsafe {
                    SetWindowRgn(hwnd, CreateRoundRectRgn(0, 0, WIDTH + 1, h + 1, 28, 28), 1);
                }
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
                );
            }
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
