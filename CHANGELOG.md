# Changelog

本文件记录 `bevy-param-conflict-probe` 各存档版本及其适配的 Bevy 版本。

## [0.2.0] - 2026-12-23

适配 Bevy **0.19.x**（最低 0.19.0）；分支 `release/bevy-0.19`，tag `v0.2.0`。

### 检测能力

与 0.1.0 / 0.3.0 保持一致：

- `ParamConflictPlugin`：`Plugin::finish` 扫描主 App + 子 App；无 `finish` 时由启动索引 0 的
  `ParamConflictScan` 扫描主世界，发现 B0001/B0002 立即 fail-fast
- `assert_no_param_conflicts(&mut App)` 测试断言 helper
- `scan_world` / `scan_world_with_scope` / `scan_app` / `scan_all_apps` 非 panic 报告收集
- 报告区分 `conflicts`（B0001/B0002 硬失败）与 `other_init_panics`（仅诊断）
- 嵌套 `#[derive(SystemParam)]`、`Startup`、`OnEnter(...)`、自定义 schedule、子 App 均可扫描
- panic hook fallback：记录未被扫描路径覆盖的 B0001/B0002（observer、`run_system`、`SystemState::new`）
- `ScanScope` 过滤、Text/JSON 输出、`log` / 可选 `tracing` 接入
- 忽略 Render 子 App `ExtractSchedule` 中 `Extract<...>` 参数的
  `bevy_render::MainWorld` 缺失 panic（避免误记入 `other_init_panics`）
- 未开启 `bevy_ecs/debug` feature 时打印 warning 并在报告 `warnings` 中提示
- 版本元数据：`PROBE_VERSION = "0.2.0"`、`SUPPORTED_BEVY_MINOR = "0.19"`

### 0.19.x 适配点

- `SystemParam::init_access` 参数为 `FilteredAccessSet`（0.20 为 `SystemAccess`）
- `System::initialize` 返回 `FilteredAccessSet`（插件忽略返回值）
- `SystemParam::get_param` 返回 `Result<Self::Item, SystemParamValidationError>`
  （0.18 为直接返回 `Self::Item`）
- observer 测试事件写法仍为 `On<Add, A>`（0.20 为 `On<Add<A>>`）
- 依赖 `bevy_app` / `bevy_ecs` / `bevy_utils` = `0.19.0`（semver 兼容 0.19.x）

### 验证

- 23 个测试通过（`cargo test --offline` 与 `--features tracing`），验证环境解析到 Bevy 0.19.1
- 真实插件集冒烟：`MinimalPlugins + LogPlugin + StatesPlugin`
- 外部真实项目验证（详见 `docs/real-project-validation.md`）：
  - `swordreforge/bevy-narcissu`（Bevy 0.19.0，视觉小说）：Main 27 个 schedule + RenderExtractApp，
    0 冲突 / 0 初始化噪声；覆盖 `OnEnter/OnExit` 状态与 `finish()+scan_all_apps`
  - `bevy_n3ri_os`（Bevy 0.19.1，大型伪 OS 桌面）：默认与 `embed-assets` 两种模式各扫描
    15 个 schedule，0 冲突 / 0 初始化噪声

## [0.1.0] - 2026-12-23

适配 Bevy **0.18.x**（最低 0.18.0）；分支 `release/bevy-0.18`，tag `v0.1.0`。

- 同一套检测能力与 23 个测试
- `SystemParam::get_param` 直接返回 `Self::Item`；`init_access` 使用 `FilteredAccessSet`
- 4 个外部 Bevy 0.18 真实项目验证 0 误报 + 注入冲突真阳性，修复 Render Extract 噪声
- 依赖 `bevy_app` / `bevy_ecs` / `bevy_utils` = `0.18.0`（semver 兼容 0.18.x）

## [0.3.0] - 2026-12-23

适配 Bevy **0.20.x**（最低 0.20.0）；`main` 分支，tag `v0.3.0`。

- 同一套核心检测能力与 22 个测试（当时尚未包含 Render Extract 噪声修复）
- `SystemParam::init_access` 使用 `SystemAccess`；observer 事件写法为 `On<Add<A>>`
- 依赖 `bevy_app` / `bevy_ecs` / `bevy_utils` = `0.20.0`（semver 兼容 0.20.x）
- 后续维护 0.3.x 时建议同步 0.1.0 的 Render Extract 噪声修复
