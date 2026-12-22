//! Pause Menu > 模组设置 > 「角色替换」标签页（通过 `bbc_mods.dll` C-ABI SDK 注册）。
//!
//! 由于 GTA 6 原生暂停设置页仅支持 `< >` 左右步进和开关两种控件（不支持下拉栏与 3D 实时渲染），
//! 本页精简为「主要角色快捷切换 + 服装编号 + 核心开关」，不再放上百项难用的左右步进栏；
//! 全部 312 个角色的竖向滚轮下拉选择与实时 3D 预览请退回游戏画面按 `F11` 直接呼出。

use std::ffi::c_void;
use std::sync::OnceLock;

use crate::sdk::{self, CValuesPush};
use crate::settings::{self, Group, Wardrobe};

fn push_str(ctx: *mut c_void, push: CValuesPush, s: &str) {
    push(ctx, s.as_ptr(), s.len());
}

/// Returns main-cast roster indices for `lead` with index 0 (`原主角`) first.
fn main_indices(lead: usize) -> Vec<usize> {
    let roster = settings::roster(lead);
    let mut out = vec![0usize];
    for i in 1..roster.len() {
        if settings::group(lead, i) == Group::Main {
            out.push(i);
        }
    }
    out
}

static L_MAIN: OnceLock<Vec<usize>> = OnceLock::new();
static J_MAIN: OnceLock<Vec<usize>> = OnceLock::new();

fn l_main() -> &'static [usize] {
    L_MAIN.get_or_init(|| main_indices(0))
}
fn j_main() -> &'static [usize] {
    J_MAIN.get_or_init(|| main_indices(1))
}

fn push_main_values(lead: usize, list: &[usize], ctx: *mut c_void, push: CValuesPush) {
    let roster = settings::roster(lead);
    let cur = settings::character_index(lead);
    if cur == 0 || list.contains(&cur) {
        push_str(ctx, push, roster[0].name);
    } else {
        // Show the character selected via F11 dropdown at slot 0 so users see their active pick.
        let s = format!("{}（下拉栏已选）", roster[cur].name);
        push_str(ctx, push, &s);
    }
    for &idx in &list[1..] {
        push_str(ctx, push, roster[idx].name);
    }
}

fn get_main_idx(lead: usize, list: &[usize]) -> usize {
    let cur = settings::character_index(lead);
    list.iter().position(|&idx| idx == cur).unwrap_or(0)
}

fn set_main_idx(lead: usize, list: &[usize], pos: usize) {
    if let Some(&idx) = list.get(pos) {
        settings::set_character(lead, idx);
        crate::log(&format!(
            "mod_settings: lead {lead} plays as {}",
            settings::character(lead).name
        ));
    }
}

extern "C" fn vals_l_main(ctx: *mut c_void, push: CValuesPush) {
    push_main_values(0, l_main(), ctx, push);
}
extern "C" fn get_l_main() -> usize {
    get_main_idx(0, l_main())
}
extern "C" fn set_l_main(pos: usize) {
    set_main_idx(0, l_main(), pos);
}

extern "C" fn vals_j_main(ctx: *mut c_void, push: CValuesPush) {
    push_main_values(1, j_main(), ctx, push);
}
extern "C" fn get_j_main() -> usize {
    get_main_idx(1, j_main())
}
extern "C" fn set_j_main(pos: usize) {
    set_main_idx(1, j_main(), pos);
}

// Outfit / look selectors (0..N)
fn push_looks(lead: usize, ctx: *mut c_void, push: CValuesPush) {
    let live = crate::wears::looks(lead);
    let own = if live > 0 { live } else { settings::character(lead).looks as usize };
    let extra = crate::wears::extra_looks(lead);
    let total = if own == 0 { 16 } else { (own + extra).min(64) };
    for i in 0..total {
        let label = if own > 0 && i >= own {
            format!("#{i}（基础皮肤/裸）")
        } else {
            format!("服装 #{i}")
        };
        push_str(ctx, push, &label);
    }
}

extern "C" fn vals_l_look(ctx: *mut c_void, push: CValuesPush) {
    push_looks(0, ctx, push);
}
extern "C" fn get_l_look() -> usize {
    settings::look(0)
}
extern "C" fn set_l_look(i: usize) {
    settings::set_look(0, i);
}

extern "C" fn vals_j_look(ctx: *mut c_void, push: CValuesPush) {
    push_looks(1, ctx, push);
}
extern "C" fn get_j_look() -> usize {
    settings::look(1)
}
extern "C" fn set_j_look(i: usize) {
    settings::set_look(1, i);
}

// Switches
extern "C" fn get_enabled() -> bool {
    !settings::restore()
}
extern "C" fn set_enabled(on: bool) {
    settings::set_restore(!on);
}

extern "C" fn get_places() -> bool {
    settings::swap_places()
}
extern "C" fn set_places(on: bool) {
    settings::set_swap_places(on);
}

extern "C" fn get_l_wardrobe() -> bool {
    settings::wardrobe(0) != Wardrobe::Off
}
extern "C" fn set_l_wardrobe(on: bool) {
    settings::set_wardrobe(0, if on { Wardrobe::Auto } else { Wardrobe::Off });
}

extern "C" fn get_l_clothes() -> bool {
    settings::lucia_clothes()
}
extern "C" fn set_l_clothes(on: bool) {
    settings::set_lucia_clothes(on);
}

extern "C" fn get_j_wardrobe() -> bool {
    settings::wardrobe(1) != Wardrobe::Off
}
extern "C" fn set_j_wardrobe(on: bool) {
    settings::set_wardrobe(1, if on { Wardrobe::On } else { Wardrobe::Off });
}

extern "C" fn get_overlay() -> bool {
    settings::overlay_enabled()
}
extern "C" fn set_overlay(on: bool) {
    settings::set_overlay_enabled(on);
}

extern "C" fn get_profiles_on() -> bool {
    settings::profiles() == settings::Profiles::On
}
extern "C" fn set_profiles_on(on: bool) {
    settings::set_profiles(if on {
        settings::Profiles::On
    } else {
        settings::Profiles::Capture
    });
}

extern "C" fn get_own_body() -> bool {
    settings::own_body()
}
extern "C" fn set_own_body(on: bool) {
    settings::set_own_body(on);
}

pub fn register_all() -> bool {
    if !sdk::init() {
        return false;
    }

    let g = "角色替换";

    sdk::register_choice(
        g,
        "charswap.lucia_main",
        "露西娅：快捷主要角色",
        "快速切换主要推荐女性角色（Mandy、Vicki、Bae-Luxe、Roxy 等）。要浏览全部 313 个角色与头像网格，请退回游戏按 F5 打开汉化菜单。",
        vals_l_main,
        get_l_main,
        set_l_main,
    );
    sdk::register_choice(
        g,
        "charswap.lucia_look",
        "露西娅：角色服装编号",
        "切换所选角色自身的预设服装编号（调整该项会自动关闭衣橱穿衣以固定显示此套服装）。",
        vals_l_look,
        get_l_look,
        set_l_look,
    );
    sdk::register_choice(
        g,
        "charswap.jason_main",
        "杰森：快捷主要角色",
        "快速切换主要推荐男性角色（Cal、Boobie Ike、Dre'Quan、Raul、Brian 等）。完整 313 角色请退回游戏按 F5 打开头像网格菜单。",
        vals_j_main,
        get_j_main,
        set_j_main,
    );
    sdk::register_choice(
        g,
        "charswap.jason_look",
        "杰森：角色服装编号",
        "切换杰森所选角色自身的预设服装编号。",
        vals_j_look,
        get_j_look,
        set_j_look,
    );

    sdk::register_switch(
        g,
        "charswap.live_preview",
        "F5 汉化头像网格菜单",
        "保持本项开启，在游戏中按 F5（或自定义热键 / 手柄 RB+十字键右）即可打开汉化头像网格菜单，支持实时搜索、按 Tab 临时预览、独立穿搭档案与格斗动作切换。",
        get_overlay,
        set_overlay,
    );
    sdk::register_switch(
        g,
        "charswap.enabled",
        "启用角色替换",
        "总开关：关闭后露西娅与杰森恢复原版外观（卸载本 Mod 前请先关闭并存读档一次）。",
        get_enabled,
        set_enabled,
    );
    sdk::register_switch(
        g,
        "charswap.swap_places",
        "互换位置（防重影）",
        "剧情或场景中遇到所选 NPC 本人时自动替换为主角外观，避免同屏出现两个相同角色。",
        get_places,
        set_places,
    );
    sdk::register_switch(
        g,
        "charswap.wardrobe_profiles",
        "按角色独立保留穿搭档案",
        "开启后切换角色再切回时自动恢复该角色之前穿的衣服（同一次游玩内有效）；关闭则仅后台记录不自动恢复。",
        get_profiles_on,
        set_profiles_on,
    );
    sdk::register_switch(
        g,
        "charswap.lucia_wardrobe",
        "露西娅：允许衣橱与商店穿衣",
        "开启后安全屋衣橱、理发店和服装店的衣物会穿在替换后的角色身上（已支持即时衣橱，换角后无需读档）。",
        get_l_wardrobe,
        set_l_wardrobe,
    );
    sdk::register_switch(
        g,
        "charswap.lucia_clothes",
        "露西娅：套用露西娅服装（保留新角色身体）",
        "开启后存档与剧情里的露西娅套装会保留当前角色的脸和身体、仅套用衣物（需开启衣橱穿衣）。",
        get_l_clothes,
        set_l_clothes,
    );
    sdk::register_switch(
        g,
        "charswap.jason_wardrobe",
        "杰森：允许衣橱与商店穿衣",
        "开启后安全屋衣橱和商店服装会穿在杰森替换的角色身上（支持即时衣橱）。",
        get_j_wardrobe,
        set_j_wardrobe,
    );
    sdk::register_switch(
        g,
        "charswap.own_body",
        "使用角色自身骨架（实验性）",
        "开启并读档后角色将使用自己的真实身高与骨骼，但停用游戏衣橱且部分过场可能异常。",
        get_own_body,
        set_own_body,
    );

    crate::log("mod_settings: registered streamlined 角色替换 tab in Pause Menu > 模组设置");
    true
}
