# VI Character Swap (`vi-char-swap`)

一个面向 Xbox Series X `1.0.2.1` 版本运行环境的**双主角全量剧情角色替换 Mod**（基于 [Cosatal/Mandy-love](https://github.com/Cosatal/Mandy-love) 与 [Sweet-Victory/protagonist-swap-mod](https://github.com/Sweet-Victory/protagonist-swap-mod) 二次开发）。

*English summary below.*

---

## 主要特性

- **全部 312 个实测可用剧情角色 + 双主角互换（每人 314 项）**：
  - 全部 312 个 `cs_*` 角色已直接对照游戏运行期 `CPedModelInfo +0x294` 与 `default_look` 表完成全量只读体检：100% 存在、100% 人类、100% 拥有独立预设服装；
  - 精准男女分类（**84 名女性 / 228 名男性**，0 未分类）并标注每个角色的**真实预设服装套数**（如 `Andrea · 35套`、`Bae-Luxe · 23套`、`Cal · 45套`、`Raul · 45套`）。
- **游戏内 `F11` 中文竖向滚动下拉栏**（手柄 `RB + 十字键右`）：
  - 纯 Win32 GDI 无焦点透明浮窗，不干扰渲染管线、DLSS / 帧生成及运行器热键（已避开 `F5`/`F7`/`F9`/`F10`）；
  - 顶部一键切换 `[露西娅]` / `[杰森]`，支持 `全部` / `推荐` / `女性` / `男性` / `多服装 (≥10套)` 分类、实时英文名/ID 搜索、鼠标滚轮与点击、`[` / `]` 切换预设服装编号；
  - 仅在按 `Enter` / 点击确认时才切换模型，避免悬停误载与崩溃。
- **暂停菜单「模组设置 → 角色替换」集成**：
  - 若环境中存在 `bbc_mods.dll`（如 VISF / VICBBE 宿主），自动通过其 C-ABI SDK 在暂停菜单注册精简快捷设置页；
  - Hook 链式挂载（支持兼容 `E9` / `FF 25` / `E8` 跳转），可与 `bbc_mods.dll` / VISF / VICBBE 共存。
- **互换位置（`swap_places`）双向实时还原**：
  - 剧情或场景中遇到当前扮演的 NPC 本人时，自动将其替换为主角外观防止同屏重影；
  - 当把主角从 **A 切换到 B**、切回原主角或关闭 `swap_places` 时，自动把场上已变身为主角的 **A 实时还原回 A 原本的外观**。
- **保留 Mandy Love 经典衣橱融合特性**：
  - 同性别女性替换支持**露西娅衣物融合（`lucia_clothes`）**，保留新角色的脸与身体、直接穿戴存档/衣橱/剧情服装；跨性别替换自动禁用女装融合并清理旧发型缓存，防止跨角色部件串模；
  - 游戏内按 **`=`** 键支持一键脱衣/穿衣（由 Z-ROX 物品分类表驱动）。

---

## 安装与使用

> 本仓库仅包含源码与构建脚本，**不包含任何二进制文件或游戏资产**。请从 **Releases** 下载 `vi-char-swap.asi`，或自行从源码编译。

| 运行器 | 放置位置 |
| --- | --- |
| **VODKA** | `mods\vi-char-swap.asi`（`vodka.exe` 同级 `mods\` 目录） |
| **VISE 插件** | `plugins\vi-char-swap.asi`（`vise_core.dll` 同级 `plugins\` 目录） |
| **larp** | 重命名为 `winmm.dll` 放到 `larp.exe` 同级目录 |
| **Darner** | 重命名为 `vi-char-swap.dll` 放到 `%LOCALAPPDATA%\darner\mods\` |

也可以将运行器目录直接拖放到 [Install.cmd](Install.cmd) 上自动识别安装。

### 游戏内操作

- **`F11`**（手柄 `RB + 十字键右`）：打开/关闭 312 角色竖向滚动下拉栏；
- **`Tab`**（或点击顶部标签）：切换编辑 `露西娅` / `杰森`；
- **`←` / `→`**：切换分类标签（`全部` / `推荐` / `女性` / `男性` / `多服装`）；
- **直接打字 `A-Z`**：实时模糊搜索；**`↑` / `↓` / 鼠标滚轮 / `PgUp` / `PgDn`** 滚动；**`Enter` / `A` / 鼠标左键** 确认切换；
- **`[` / `]`**：切换所选角色自身的预设服装编号；
- **`F2`**：切换到快捷开关页（总开关、互换位置、衣橱穿衣、改快捷键等）；
- **`=`**：一键脱衣 / 穿衣；
- 首次换角后建议**手动保存并重新读档一次**，让安全屋衣橱与服装系统完全同步。

### 配置文件

首次运行会在 DLL 同级自动生成 `protagonist-swap.ini`（游戏内修改实时生效并自动持久化），运行日志位于同级 `protagonist-swap.log`。

---

## 安全卸载（重要）

若在替换状态下保存了存档，卸载前请按以下顺序操作，以免存档保留其他 NPC 的服装部件：

1. 将 `mod = off`（可在 `F11 -> F2`、暂停菜单「模组设置」或 `protagonist-swap.ini` 中关闭）；
2. 进游戏手动保存一次，再重新读取刚存的档；
3. 分别切换露西娅和杰森各保存一次后退出游戏；
4. 删除 `vi-char-swap.asi`（或 `winmm.dll` / `vi-char-swap.dll`）与 `protagonist-swap.ini`。

---

## 从源码构建

需要 Rust 工具链（`msvc` target）：

```powershell
# 仅构建到 .\dist\vi-char-swap.asi
.\build-and-deploy.ps1

# 构建并部署到指定运行器 mods 目录
.\build-and-deploy.ps1 -DeployTo "D:\Path\To\Runner\mods"

# 运行单元测试
cd source
cargo test --lib
```

---

## English Summary

**VI Character Swap (`vi-char-swap`)** is a dual-protagonist character swap mod for game build `1.0.2.1`, forked from [Cosatal/Mandy-love](https://github.com/Cosatal/Mandy-love) and [Sweet-Victory/protagonist-swap-mod](https://github.com/Sweet-Victory/protagonist-swap-mod).

- **312 audited story characters** (84 female, 228 male) verified directly against live `CPedModelInfo +0x294` & `default_look`, complete with exact outfit counts.
- **In-game `F11` vertical dropdown** (controller `RB + D-Pad Right`) with search, category filters (`All`, `Featured`, `Female`, `Male`, `10+ Outfits`), mouse wheel/click support, and outfit selector (`[` / `]`).
- **Pause Menu > Mod Settings integration** via `bbc_mods.dll` C-ABI SDK, with clean hook chaining compatible with VISF / VICBBE.
- **Live bidirectional `swap_places`**: when switching from character **A** to **B** (or disabling the swap), world NPCs of **A** previously disguised as the protagonist are restored back to their original look immediately.
- **Clothing merge (`lucia_clothes`) & `=` naked toggle** preserved for same-gender swaps, with cross-gender hair/clothing isolation.

---

## License & Credits

Licensed under **GNU General Public License v3.0 or later** (see [LICENSE](LICENSE)).

- **[Cosatal/Mandy-love](https://github.com/Cosatal/Mandy-love)** & **[Sweet-Victory/protagonist-swap-mod](https://github.com/Sweet-Victory/protagonist-swap-mod)**: upstream protagonist-swap engine, outfit composer, and `swap_places` hooks (GPL-3.0).
- **Darner (`callhook`)** by TrustNo1 and contributors: inline hook mechanism.
- **Menyoo DX12 3.1.0 (`names.json`)** (MIT): `cs_*` character model key catalog.
- **KLVS & Z-ROX**: wearable/identity item classification tables in `source/src/zrox.rs` (GPL-3.0-or-later, see `source/NOTICE-Z-ROX.md`).
- **[Modmee Character Editor](https://github.com/Modmee/modmee-character-editor)** (GPL-3.0): clothing-merge & naked-toggle design ported to Rust.
- **[fxceless/bbc-mods](https://github.com/fxceless/bbc-mods)**: Pause Menu Mod Settings C-ABI SDK.
