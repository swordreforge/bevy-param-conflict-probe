# Changelog

本文件记录 `bevy-param-conflict-probe` 各存档版本及其适配的 Bevy 版本。

## [0.1.0] - 2026-12-23

适配 Bevy **0.18.x**（最低 0.18.0）；作为 Bevy 0.18 检测插件的首个存档版本
（分支 `release/bevy-0.18`，tag `v0.1.0`）。

### 检测能力

- `ParamConflictPlugin`：`Plugin::finish` 扫描主 App + 子 App；无 `finish` 时由启动索引 0 的
  `ParamConflictScan` 扫描主世界，发现 B0001/B0002 立即 fail-fast
- `assert_no_param_conflicts(&mut App)` 测试断言 helper
- `scan_world` / `scan_world_with_scope` / `scan_app` / `scan_all_apps` 非 panic 报告收集
- 报告区分 `conflicts`（B0001/B0002 硬失败）与 `other_init_panics`（仅诊断）
- 嵌套 `#[derive(SystemParam)]`、`Startup`、`OnEnter(...)`、自定义 schedule、子 App 均可扫描
- panic hook fallback：记录未被扫描路径覆盖的 B0001/B0002（observer、`run_system`、`SystemState::new`）
- `ScanScope` 过滤、Text/JSON 输出、`log` / 可选 `tracing` 接入
- 未开启 `bevy_ecs/debug` feature 时打印 warning 并在报告 `warnings` 中提示
- 版本元数据：`PROBE_VERSION = "0.1.0"`、`SUPPORTED_BEVY_MINOR = "0.18"`

### 0.18.x 适配点

- `SystemParam::init_access` 的参数为 `FilteredAccessSet`（0.20 为 `SystemAccess`）
- `System::initialize` 返回 `FilteredAccessSet`（插件忽略返回值，核心扫描逻辑无需改动）
- observer 测试事件写法为 `On<Add, A>`（0.20 为 `On<Add<A>>`）
- 依赖 `bevy_app` / `bevy_ecs` / `bevy_utils` = `0.18.0`（semver 兼容 0.18.x）

### 验证

- 23 个测试通过（`cargo test --offline` 与 `--features tracing`），验证环境解析到 Bevy 0.18.1
- 真实插件集冒烟：`MinimalPlugins + LogPlugin + StatesPlugin`
- 外部真实项目验证：4 个 Bevy 0.18 项目（bevy-2d-pixelperfect、Dead-Angle、baogames、
  castle-fight）0 冲突 / 0 误报；注入冲突可在 `finish()` 阶段准确定位
  （详见 `docs/real-project-validation.md`）
- 修复真实项目 Render 子 App 的 `ExtractSchedule` 中 `Extract<...>` 参数因缺少
  `bevy_render::MainWorld` 被误记入 `other_init_panics` 的噪声问题

## [0.3.0] - 2026-12-23

适配 Bevy **0.20.x**（最低 0.20.0）；`main` 分支存档，tag `v0.3.0`。

- 同一套检测能力与 22 个测试
- `SystemParam::init_access` 使用 `SystemAccess`；observer 事件写法为 `On<Add<A>>`
- 依赖 `bevy_app` / `bevy_ecs` / `bevy_utils` = `0.20.0`（semver 兼容 0.20.x）

## [0.2.x] - 预留

预留用于 Bevy 0.19.x（如有需要），当前未发布。
