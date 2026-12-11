# Myth Survivors

Myth Survivors 的游戏创意来自 Aethus 的 [Azeroth Survivors](https://wow.aethus.pl/)。我们使用 Myth Engine 和 Menilla 复刻了这款游戏。

Myth Survivors 是一款用 Rust 编写的第三人称幸存者游戏。选一个职业进入区域，在怪潮中走位、积累经验、选择升级，击败该区域的最终首领。Windows 客户端和 WebGPU 浏览器版共用同一套固定步长战斗模拟。[在线试玩](https://wow.panxinmiao.com/)

这个项目展示了如何把一款游戏接到 Myth 上。游戏负责怪潮、技能、掉落与进度，Menilla 负责读取 WoW 1.12.1 的地图、模型、动画与界面数据，Myth 负责渲染和平台接入。[Myth Engine](https://github.com/panxinmiao/myth) · [Menilla](https://github.com/panxinmiao/menilla) · [开发指南](docs/development.md)

## 在本机运行

从仓库根目录执行。安装 Rust 和 Windows MSVC C++ 构建工具后，rustup 会使用仓库固定的工具链。Cargo 从 crates.io 获取 Myth Engine 0.4.0，从 GitHub 获取锁定提交的 Menilla。首次获取依赖需要联网。[依赖版本](Cargo.toml) · [解析结果](Cargo.lock)

```powershell
cargo fetch --locked
cargo test --locked -p survivors_core --lib
cargo build --release --locked -p survivors_client --bin myth-survivors
```

规则测试可以在没有游戏安装和显卡的环境中运行。进入 3D 战场需要自行准备与游戏匹配的独立 MPQ 包。已有该包时，在仓库根目录运行：

```powershell
.\target\release\myth-survivors.exe --data "X:\Packs\myth-survivors.mpq"
```

从本机素材生成 MPQ 时，向以下脚本传入自己的 Azeroth Survivors 参考数据、匹配的 WoW 1.12.1 数据和 x64 StormLib。脚本只读输入，并在写入 `assets/packs/myth-survivors.mpq` 前逐文件回读校验。[资源包构建与校验](docs/development.md#资源包)

```powershell
.\scripts\Build-Assets.ps1 -ReferenceData "X:\AzerothSurvivors\Data" `
  -WowData "X:\WoW-1.12.1\Data" -StormLib "X:\Tools\StormLib.dll"
```

同一份资源包可以供本地 WebGPU 客户端使用。下面的脚本准备 WASM 工具、生成 `web/dist` 并启动本机 HTTP 服务。用支持 WebGPU 的桌面浏览器打开 `http://127.0.0.1:8090/`。浏览器进度存放在该站点自己的存储中。[Web 启动参数](docs/development.md#web-客户端)

```powershell
.\scripts\Setup-Web.ps1
.\scripts\Build-Web.ps1
.\scripts\Start-Web.ps1 -Data "X:\Packs\myth-survivors.mpq"
```

## 操作

| 操作 | 输入 |
| --- | --- |
| 开始 | Enter / 点击进入区域 |
| 前进、后退、转身 | W/S、A/D |
| 侧移 | Q/E；右键按住时 A/D 侧移 |
| 镜头 | 左键观察、右键瞄准、滚轮缩放、Home 复位 |
| 选择目标 | 左键点击怪物；Tab 按距离循环；点击空地取消，拖动镜头不会选中 |
| 跳跃、走跑 | Space、数字小键盘 / |
| 升级选择、重抽 | 1/2/3 或点击；左右键浏览、Enter 确认；R 重抽 |
| 宝箱/装备 | 靠近宝箱3码自动购买；1/2/3或鼠标选装备，菜单“军械库”管理永久装备 |
| 角色面板 | C / 动作栏右侧角色按钮 |
| 天赋面板 | N / 动作栏右侧天赋按钮；战斗中暂停只读，关闭恢复 |
| 天赋加点/退点 | 军械库天赋图标左键学习、右键遗忘；前置依赖和层级点数必须仍然成立 |
| 本机选项 | 主菜单 / 暂停菜单“选项”；支持应用、取消和恢复默认 |
| 种族天赋 | 动作栏右侧显示当前种族能力，由核心按各族条件自动触发，显示真实冷却与提示 |
| 暂停、恢复 | Esc；失焦自动暂停 |
| 重开 | 暂停/结算界面 R；结算亦可 Enter |

## 开发入口

- `crates/survivors_core` 包含职业、技能、升级及战斗规则。新增内容可从职业定义和公共施法入口开始。[职业定义](crates/survivors_core/src/content/classes/mod.rs)
- `crates/survivors_client` 把输入转换为模拟指令，将快照和事件提交给场景、UI 与音频系统。[客户端入口](crates/survivors_client/src/lib.rs)
- `crates/survivors_i18n` 提供中英文文本。可用 `--locale en-US` 临时切换本机语言。[文本查询与格式化](crates/survivors_i18n/src/lib.rs)

## 来源与许可

项目代码沿用 MIT 或 Apache-2.0 双许可，相关作者声明随源码保留。浏览器中文后备字体采用 SIL OFL 1.1。第三方游戏数据、原作文本及商标有各自的权利归属；运行所需的 MPQ 由使用者自行提供。[MIT](LICENSE-MIT) · [Apache-2.0](LICENSE-APACHE) · [字体来源和许可](web/fonts/README.md) · [代码来源记录](BENILLA.lock.json)
