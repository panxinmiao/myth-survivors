# Myth Survivors 开发指南

## 从一个技能看代码结构

职业定义列出了技能与天赋。改动一个技能时，先在对应职业的目录找到它的稳定 ID 和定义，再看战斗模拟如何选择目标、触发效果并结算伤害。[职业定义](../crates/survivors_core/src/content/classes/mod.rs) · [技能执行](../crates/survivors_core/src/simulation/classes/mod.rs)

Windows 和 Web 客户端都将玩家输入转换为模拟命令。每个固定步长结束后，客户端利用快照更新场景和界面，并根据事件播放音效与特效。修改技能冷却或伤害时，可单独运行规则测试。[命令](../crates/survivors_core/src/model/commands.rs) · [快照](../crates/survivors_core/src/model/snapshots.rs) · [事件](../crates/survivors_core/src/model/events.rs)

```powershell
cargo test --locked -p survivors_core --lib
```

技能名称和界面文本通过稳定的键查询。新增界面文案时，在对应的中英文词表补齐同一个键，运行 `cargo test --locked -p survivors_i18n --lib` 检查。[中文界面词表](../crates/survivors_i18n/locales/application-zh-CN.json) · [英文界面词表](../crates/survivors_i18n/locales/application-en-US.json)

## 资源包

`Build-Assets.ps1` 读取本机 Azeroth Survivors 和 WoW 1.12.1 的两个 `Data` 目录。脚本通过 Python 3.11 或更高版本调用 x64 StormLib 写入 MPQ，并按锁文件校验 DLL 的 SHA-256。可在命令行传入路径，或设置 `MYTH_SURVIVORS_REFERENCE_DATA`、`MYTH_SURVIVORS_WOW_DATA` 和 `MYTH_SURVIVORS_STORMLIB`。[构建脚本](../scripts/Build-Assets.ps1) · [StormLib 版本与校验值](../scripts/asset_tools.lock.json)

构建成功后，Windows 客户端与本机 Web 服务都可以读取 `assets/packs/myth-survivors.mpq`。扫描失败时先查看 `artifacts/asset-pipeline/scan.json` 中缺失的资源路径。更新已有包时显式传入 `-Replace`，脚本会先用游戏的 Rust 读取器逐文件校验新包。[资源包校验与写入](../scripts/pack_assets.py)

## Web 客户端

`Setup-Web.ps1` 安装 WASM 编译目标与匹配项目版本的 wasm-bindgen。`Build-Web.ps1` 生成静态站点，`Start-Web.ps1` 提供页面及 MPQ 中的单个资源。默认地址为 `http://127.0.0.1:8090/`，可用 `-Bind 127.0.0.1:8091` 改端口。[准备工具](../scripts/Setup-Web.ps1) · [构建站点](../scripts/Build-Web.ps1) · [启动服务](../scripts/Start-Web.ps1)

在游戏地址后加 `?locale=en-US&seed=42` 可用英文启动并指定随机种子，便于复现对局。浏览器按站点保存进度，调试已有存档时请使用原地址与端口。[浏览器启动参数](../crates/survivors_client/src/app/web_launch.rs)
