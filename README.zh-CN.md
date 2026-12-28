[English](README.md) · [Русский](README.ru.md) · **简体中文** · [Español](README.es.md)

# Runekeeper

**放心尝试《艾尔登法环》模组，存档和游戏文件始终尽在掌握。**

[![CI](https://github.com/n0bl3z/runekeeper/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/n0bl3z/runekeeper/actions/workflows/ci.yml)
![Linux x64](https://img.shields.io/badge/Linux-x64-2ea44f?logo=linux&logoColor=white)
![Windows](https://img.shields.io/badge/Windows-no%20build%20yet-lightgrey)
![Rust](https://img.shields.io/badge/Rust-1.100-b7410e?logo=rust&logoColor=white)
![Tauri](https://img.shields.io/badge/Tauri-2-24c8db?logo=tauri&logoColor=white)
![Svelte](https://img.shields.io/badge/Svelte-5-ff3e00?logo=svelte&logoColor=white)
![ME3](https://img.shields.io/badge/ME3-0.14.0-c9a24b)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue)](LICENSE)

Runekeeper 是一款基于 [ME3](https://github.com/garyttierney/me3) 的《艾尔登法环》本地模组管理器，面向 Linux，适用于合法安装的游戏。名称暂定。

> [!IMPORTANT]
> **这是早期预览版。** 目前仅用虚拟的游戏、Steam 和测试模组做过验证，**从未在真实游戏上运行过**。应用界面目前**只有俄语**。

![Runekeeper 主界面](docs/ui-screenshots/1586x992/home.jpg)

<sub>所有截图均为演示数据：模组、数字和版本都是虚构的。部分按钮带锁，表示功能尚未完成。</sub>

## 功能

- **自动查找游戏**：扫描 Steam 游戏库，也可手动指定文件夹，并检查 Proton 或 Wine 环境。
- **配置档案**：每个档案有独立的模组、加载顺序和存档，切换时无需重新安装。
- **安全导入**：支持 ZIP、7z 或文件夹，安装前可预览。RAR、加密和分卷压缩包会被拒绝，并给出处理建议。
- **冲突与依赖**：显示文件重叠；依赖关系由你自己指定。
- **版本与回滚**：支持单个模组或整套组合，并可校验和修复文件。
- **诊断（Mod Doctor）**：集中列出问题，可导出不含个人信息的报告。
- **安全模式**：在使用测试存档的档案副本上，帮你找出导致故障的模组。
- **存档备份**：带完整性校验，可固定和恢复。
- **按需安装 ME3**：点击按钮下载固定版本，并校验哈希值。

## 截图

演示数据。

### 模组与加载顺序

![模组与加载顺序](docs/ui-screenshots/1586x992/mods.jpg)

### 诊断

![诊断](docs/ui-screenshots/1586x992/doctor-warnings.jpg)

### 存档备份

![存档备份](docs/ui-screenshots/1586x992/saves.jpg)

### 安全模式

![安全模式](docs/ui-screenshots/1586x992/safe-mode-step.jpg)

## 完成情况

“已完成”指已实现并在虚拟测试数据上验证过，**并未**在真实游戏上验证。

| 功能 | 状态 |
|---|---|
| 查找游戏（Steam、额外游戏库、Proton、Wine） | 已完成 |
| 导入 ZIP、7z 和文件夹 | 已完成 |
| 配置档案、加载顺序、冲突 | 已完成 |
| 版本、回滚、文件校验 | 已完成 |
| 诊断、依赖、安全模式 | 已完成 |
| 独立存档、备份、恢复 | 已完成 |
| 手动删除历史记录 | 已完成 |
| 经 Steam + Proton 启动并返回原版 | 已完成，未在真实游戏上验证 |
| 不经 Steam、用 Wine 启动（[详情](docs/testing/C02.md)） | **实验性** |
| 自定义代理 DLL（[详情](docs/testing/C04.md)） | **实验性** |
| 大型模组：导入与设置 | **实验性**，暂不能启动 |
| 从 GitHub 和 Nexus Mods 下载 | 计划中 |
| 导出与分享模组组合 | 计划中 |
| Seamless Co-op 设置 | 计划中 |
| 英文界面、安装程序、签名更新 | 计划中 |
| 支持 Windows 和 Steam Deck | 计划中 |

## 支持平台

| 平台 | 状态 |
|---|---|
| Linux x64 | 主要平台。在 CachyOS 上开发；其他发行版上的窗口界面未验证 |
| Windows | 暂无可下载版本。CI 会构建并运行测试，但启动游戏、存档操作和安装 ME3 均已禁用 |
| SteamOS / Steam Deck | 未验证 |

## 安装

**目前还没有正式发布的版本。** 首个预览版将**仅支持 Linux**（AppImage），届时会发布在 [Releases 页面](https://github.com/n0bl3z/runekeeper/releases)。在此之前，请从源码构建（见下文）。发布之后：

1. 下载 AppImage。
2. 添加执行权限：`chmod +x Runekeeper*.AppImage`。
3. 运行。如果提示缺少 FUSE，请加上 `--appimage-extract-and-run`。

需要通过 Steam 安装并使用 Proton 运行的《艾尔登法环》。暂无 Windows 版本。

## 快速上手

界面为俄语，下面同时给出按钮原文。

1. 打开应用，它会自动查找游戏；若找不到，请指定文件夹。
2. 选择启动环境，然后创建档案：**Создать профиль**。
3. 安装引擎：**Установить ME3…**。
4. 添加模组：**Добавить мод**，安装前先查看预览。
5. 打开 **Диагностика**（诊断），处理报告的问题。
6. 启动 Steam，点击 **Играть**（开始游戏），选择存档所属账号，同意复制存档后启动。
7. 想玩原版时，使用 Vanilla 档案：游戏由 Steam 启动。

## 从源码构建

需要 Rust 1.100.1（`rust-toolchain.toml`，rustup 会自动选用）、Node 26.15.0（`.node-version`）、npm 12.2.3，以及 [Tauri 2 系统依赖](https://v2.tauri.app/start/prerequisites/)（Linux 上为 WebKitGTK 4.1）。

```sh
git clone https://github.com/n0bl3z/runekeeper.git
cd runekeeper/apps/desktop
npm ci
npm run tauri dev                    # 开发模式
npm run tauri build -- -- --locked   # 发布版二进制文件: ../../target/release/runekeeper
```

检查命令（`test:ui` 需要 Chromium）：

```sh
# apps/desktop
npm run lint && npm run check && npm test && npm run build && npm run test:ui
# 仓库根目录（需先执行 npm run build）
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

## 如何保护存档和游戏文件

- **带模组启动不会修改你的常规存档 `ER0000.sl2`。** 档案使用独立副本，且须经你同意才会创建。
- **备份**用 SHA-256 校验。每个档案最多保留 10 份；多余的经你同意才删除，固定的备份永不删除。
- **恢复**前会先备份当前状态；游戏运行时拒绝恢复。
- 带模组的存档绝不会自动搬回原版。
- **不修改游戏文件。** 唯一例外是实验性的代理 DLL 功能：它为单次启动把文件放入游戏目录，结束后移除。故障后的恢复仍在修复中，请勿依赖。这些 DLL 存在期间，不要另行通过 Steam 启动游戏。
- 带模组时通过 ME3 启动，不连接官方在线服务。这**并不**保证你不会被封禁。

任何工具都不能代替你自己的存档备份。首次尝试前请先备份重要存档。

## 大型模组

大型重制模组（Reforged、The Convergence 等）可以导入、识别、配置并管理版本。**目前禁止启动以它们为基础的组合**：尚未证实它们能使用独立存档。真实发布版本未经测试，也未内置现成配方。

## 项目结构

业务逻辑位于 Rust crate 中，Svelte 界面通过 Tauri 命令调用。

```
apps/desktop/src/          Svelte 5 界面
apps/desktop/src-tauri/    Tauri 2 应用与命令
apps/desktop/e2e/          界面及端到端检查
crates/er-core/            数据模型、规则、依赖、安全模式
crates/er-storage/         SQLite 与应用目录
crates/er-platform/        查找 Steam、Proton、Wine 和游戏
crates/er-providers/       压缩包、导入、大型模组
crates/er-launch/          启动会话、存档、ME3 配置
docs/                      需求、决策、测试报告（俄语）
```

## 路线图

| 阶段 | 内容 | 状态 |
|---|---|---|
| 0.0–0.1 | 技术实验与 MVP：本地模组、档案、启动 | 虚拟数据上已完成 |
| 0.2 | 可靠性、Wine、安全模式、代理 DLL、Flatpak/SteamOS | 进行中 |
| 0.3 | 模组来源：GitHub、Nexus Mods、按依赖安装 | 计划中 |
| 1.0 | 分享组合、Seamless Co-op、英文界面、Steam Deck、安装程序 | 计划中 |
| 更远 | 旧版 ME2、更多来源、合并游戏参数与文本 | 设想 |

## 参与贡献

欢迎提交 issue 和 pull request，尤其是来自真实 Linux 环境的反馈（请勿附带存档或个人路径）。请先阅读 [AGENTS.md](AGENTS.md)、[docs/SPEC.md](docs/SPEC.md)、[docs/STATUS.md](docs/STATUS.md) 和 [docs/DESIGN.md](docs/DESIGN.md)（均为俄语），提交前运行上述检查。

## 致谢

Runekeeper 建立在 Gary Tierney 及贡献者开发的 [ME3](https://github.com/garyttierney/me3) 之上，模组加载正是由它完成。谢谢！

## 许可证

代码采用 [MIT 许可证](LICENSE)。仓库内的字体另按 SIL OFL 1.1 授权：[Noto Sans](apps/desktop/src/assets/fonts/NotoSans-OFL.txt)、[Source Serif 4](apps/desktop/src/assets/fonts/SourceSerif4-OFL.txt)。

## 免责声明

本项目与 FromSoftware 和 Bandai Namco 无任何关联，也未获其认可。Elden Ring 是其权利人的商标。
