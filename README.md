# VI Character Swap (`vi-char-swap`)

一个面向 Xbox Series X `1.0.2.1` 版本运行环境的**双主角全量剧情角色替换 Mod（v2.0.0）**，基于 [Cosatal/Mandy-love](https://github.com/Cosatal/Mandy-love) 与 [Sweet-Victory/protagonist-swap-mod](https://github.com/Sweet-Victory/protagonist-swap-mod)（已同步至 `alpha-2.5.1` 核心机制）二次开发。

*English summary below.*

---

## 主要特性

- **汉化版 `F5` 头像网格菜单**（手柄 `RB + 十字键右`，热键可在菜单内自由重绑）：
  - 完整复刻 Protagonist Swap 2.4/2.5 的左上角紧凑双卡片 + 4 列圆形头像网格设计并全面中文化；
  - **直接从玩家本地游戏文件（`data\ttdb\ui\ttdb_ui.ttpf`）解码 BC7 真实角色头像**（不携带任何游戏资产，亦支持在 `protagonist-swap-pictures\<id>.png` 放自定义头像，无头像角色显示字母圆徽）；
  - **IAT 输入隔离（`iat.rs`）**：菜单打开或搜索输入期间自动屏蔽游戏对键盘与 Xbox 手柄的响应，打字搜角色不会误触移动/手机；
  - **按 `Tab` / 手柄 `LB` 按需即时预览**：选角网格内可先上身预览而不落盘，按 `Enter`/`A` 确认，按 `Esc`/`B` 取消即还原。
- **全部 313 个实测剧情角色 + 双主角互换（每人 315 项）**：
  - 在 312 名引擎体检角色（84 女 / 228 男，含真实服装套数）基础上补入任务 *Safe Word* 的第 313 名角色 **Samantha**（85 女 / 228 男，0 未分类）。
- **免保存读档的「即时衣橱」+ 按角色独立「穿搭档案」**：
  - 换角当帧自动刷新游戏原生服装注册表 `BASE` 槽并通知监听器，**无需保存再读档**即可直接使用安全屋衣橱、服装店、理发店与防弹衣；
  - 菜单内开启「穿搭档案」后，切角时自动将每个角色的当前穿搭与套装记录到 `protagonist-swap-wardrobe\`，同次游玩内切回自动还原并附带防脚本回滚保护（Guard）。
- **独立角色骨架（`角色骨架`）与格斗动作切换（`格斗动作`）**：
  - 支持露西娅/杰森互换格斗动作或采用角色自身动作（读档后生效）；
  - 支持实验性「角色骨架」模式（使用目标角色自身骨骼与身高比例，并自动借用主角身份与状态块修复红血条）。
- **完整保留 `vi-char-swap` / Mandy Love 经典增强**：
  - 暂停菜单「模组设置 → 角色替换」C-ABI 集成与 `bbc_mods.dll` Hook 链式挂载（含 VODKA/Darner `PAGE_EXECUTE_WRITECOPY` 回退）；
  - 同性别女性替换支持**露西娅服装融合（`服装融合`）**，跨性别自动隔离；游戏内按 **`=`** 键一键脱衣/穿衣；
  - 双向实时 `互换位置`（防重影，切角或关闭时自动把场上伪装 NPC 实时还原）、同伴实时换模与 0.85s 闪烁循环抑制。

---

## 安装与使用

> 本仓库仅包含源码与构建脚本，**不包含任何二进制文件或游戏资产**。请从 **Releases** 下载 `vi-char-swap.asi`，或自行从源码编译。

| 运行器 | 放置位置 |
| --- | --- |
| **VODKA** | `mods\vi-char-swap.asi`（`vodka.exe` 同级 `mods\` 目录） |
| **Larp More Better** | `mods\vi-char-swap.asi`（`bin\larp*.exe` 上级目录的 `mods\`） |
| **VISE 插件** | `plugins\vi-char-swap.asi`（`vise_core.dll` 同级 `plugins\` 目录） |
| **larp / CNF** | 重命名为 `winmm.dll` 放到 `larp.exe` 同级目录 |
| **Darner** | 重命名为 `vi-char-swap.dll` 放到 `%LOCALAPPDATA%\darner\mods\` |

也可以将运行器目录直接拖放到 [Install.cmd](Install.cmd) 上自动识别安装。

### 游戏内操作

- **`F5`**（手柄 `RB + 十字键右`）：打开/关闭汉化版头像网格菜单（可在「菜单热键」行改为 `F11` 等任意键）；
- **主界面**：`↑` / `↓` 移动行，`←` / `→` 切换主要角色或开关；在「露西娅扮演 / 杰森扮演」行按 **`Enter` / `A`** 进入全部 313 人头像网格；
- **头像网格**：直接打字 `A–Z` 搜索，`↑↓←→` / 滚轮 / `PgUp`/`PgDn`（手柄 `X`/`Y` 跳分组）浏览，**`Tab` / `LB` 临时预览**，**`Enter` / `A` 确认切换**，`Esc` / `B` 返回；
- **`=`**：一键脱衣 / 穿衣。

### 配置文件

首次运行会在 DLL 同级生成 `protagonist-swap.ini`（游戏内修改实时生效并持久化，支持 UTF-8/UTF-16 记事本编辑），运行日志位于同级 `protagonist-swap.log`，穿搭档案保存在 `protagonist-swap-wardrobe\`。

---

## 安全卸载（重要）

1. 在 `F5` 菜单将「总开关」设为 `关闭`（或在 `protagonist-swap.ini` 中设 `mod = off`）；
2. 进游戏手动保存一次，再重新读取刚存的档；
3. 分别切换露西娅和杰森各保存一次后退出游戏；
4. 删除 `vi-char-swap.asi`（或 `winmm.dll` / `vi-char-swap.dll`）、`protagonist-swap.ini` 与 `protagonist-swap-wardrobe\`。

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

**VI Character Swap (`vi-char-swap` v2.0.0)** is a dual-protagonist character swap mod for game build `1.0.2.1`, combining [Cosatal/Mandy-love](https://github.com/Cosatal/Mandy-love) with [Sweet-Victory/protagonist-swap-mod](https://github.com/Sweet-Victory/protagonist-swap-mod) (`alpha-2.5.1`).

- **Localized Chinese F5 picture-grid menu** (controller `RB + D-Pad Right`, rebindable) with real BC7 portraits decoded from the player's local `ttdb_ui.ttpf`, IAT input blocking (`iat.rs`), and on-demand `Tab` / `LB` live preview.
- **313 story characters** (85 female, 228 male, including Samantha) with verified outfit counts.
- **Instant Wardrobe & Per-Character Wardrobe Profiles** (no save/reload needed after switching), **Own Body & Moves**, Pause Menu Mod Settings SDK integration, hook chaining, `lucia_clothes` merge, `=` naked toggle, and live bidirectional `swap_places`.

---

## License & Credits

Licensed under **GNU General Public License v3.0 or later** (see [LICENSE](LICENSE)).

- **[Sweet-Victory/protagonist-swap-mod](https://github.com/Sweet-Victory/protagonist-swap-mod)** (`alpha-2.0`–`2.5.1`) & **[Cosatal/Mandy-love](https://github.com/Cosatal/Mandy-love)**: protagonist-swap engine, F5 picture-grid menu, TTDB/BC7 portrait decoder, instant wardrobe registry, wardrobe profiles, Body/Moves, and clothing merge (GPL-3.0-or-later).
- **Darner (`callhook`)** by TrustNo1 and contributors: inline hook mechanism.
- **Menyoo DX12 3.1.0 (`names.json`)** (MIT) & community contributors (Samantha PR #43, VODKA `VirtualProtect` PR #40, live preview PR #37, wardrobe lock fix PR #23).
- **KLVS & Z-ROX** (`source/src/zrox.rs`, GPL-3.0-or-later) & **[Modmee Character Editor](https://github.com/Modmee/modmee-character-editor)** (GPL-3.0).
- **[fxceless/bbc-mods](https://github.com/fxceless/bbc-mods)**: Pause Menu Mod Settings C-ABI SDK.
