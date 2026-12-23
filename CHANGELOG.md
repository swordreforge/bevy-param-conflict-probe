# Changelog

本文件记录 `bevy-param-conflict-probe` 各存档版本及其适配的 Bevy 版本。

## [0.3.1] - 2026-12-23

适配 Bevy **0.20.x**（最低 0.20.0）；分支 `release/bevy-0.20`，tag `v0.3.1`。

### 修复

- 修复 0.3.0 在真实 Bevy 0.20 项目 `finish()` 扫描 Render 子 App 时，把
  `ExtractSchedule` 中 `Extract<...>` 参数的
  `Requested resource bevy_extract::extract_plugin::MainWorld does not exist`
  误记为 `other_init_panics`（BlueRush 实测 112 条噪声）的问题。
  现在统一忽略“初始化期缺少 `MainWorld` 的提取上下文 panic”，0.18/0.19/0.20 三种资源路径均覆盖。

### 验证

- 23 个测试通过（`cargo test --offline` 与 `--features tracing`），验证环境解析到 Bevy 0.20.1
- 真实插件集冒烟：`MinimalPlugins + LogPlugin + StatesPlugin`
- 外部真实项目验证（详见 `docs/real-project-validation.md`）：
  - `jbehadev/bluerush`（Bevy **0.20.0**，Cargo.lock 固定）：15 个 schedule，0 冲突 / 0 噪声；
    `ParamConflictPlugin::default() + finish() + scan_all_apps` 下 Main 与 RenderExtractApp 均干净
  - `Min3r0/washing-monastic`（Bevy 0.20.1，roguelike）：23 个 schedule，0 冲突 / 0 噪声
  - `edbfi/icarus-bevy`（Bevy 0.20.1，headless server，最小 bevy feature）：8 个 schedule，0 冲突 / 0 噪声
  - BlueRush 注入冲突真阳性：`Update` 中加入 `Query<&mut Transform>` + `Query<&Transform>`
    后 `finish()` 立即报告 B0001 并定位到 `BlueRush::probe_injected_conflict`

## [0.3.0] - 2026-12-23

适配 Bevy **0.20.x** 的早期存档；tag `v0.3.0`，未包含 Render Extract 噪声修复与外部真实项目验证。

- 22 个测试（当时）
- `SystemParam::init_access` 使用 `SystemAccess`；observer 事件写法为 `On<Add<A>>`
- 依赖 `bevy_app` / `bevy_ecs` / `bevy_utils` = `0.20.0`（semver 兼容 0.20.x）

## [0.2.0] - 2026-12-23

适配 Bevy **0.19.x**（最低 0.19.0）；分支 `release/bevy-0.19`，tag `v0.2.0`。

- 23 个测试；外部真实项目：`swordreforge/bevy-narcissu`（0.19.0，27 schedule + RenderExtractApp）
  与 `bevy_n3ri_os`（0.19.1，默认与 `embed-assets` 两种模式各 15 schedule）0 冲突 / 0 噪声
- `SystemParam::init_access` 使用 `FilteredAccessSet`；`get_param` 返回 `Result<Item, SystemParamValidationError>`
- 已包含 Render Extract 噪声修复（`bevy_render::MainWorld`）
- 依赖 `bevy_app` / `bevy_ecs` / `bevy_utils` = `0.19.0`（semver 兼容 0.19.x）

## [0.1.0] - 2026-12-23

适配 Bevy **0.18.x**（最低 0.18.0）；分支 `release/bevy-0.18`，tag `v0.1.0`。

- 同一套检测能力与 23 个测试
- `SystemParam::get_param` 直接返回 `Self::Item`；`init_access` 使用 `FilteredAccessSet`
- 4 个外部 Bevy 0.18 真实项目（bevy-2d-pixelperfect、Dead-Angle、baogames、castle-fight）
  验证 0 误报 + 注入冲突真阳性，修复 Render Extract 噪声
- 依赖 `bevy_app` / `bevy_ecs` / `bevy_utils` = `0.18.0`（semver 兼容 0.18.x）
