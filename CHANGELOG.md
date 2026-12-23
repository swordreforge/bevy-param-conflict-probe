# Changelog

本文件记录 `bevy-param-conflict-probe` 各存档版本及其适配的 Bevy 版本。

## [0.3.0] - 2026-12-23

适配 Bevy **0.20.x**（最低 0.20.0）；作为 Bevy 0.20 检测插件的首个存档版本。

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
- 版本元数据：`PROBE_VERSION = "0.3.0"`、`SUPPORTED_BEVY_MINOR = "0.20"`

### 验证

- 22 个测试通过（`cargo test --offline` 与 `--features tracing`）
- 真实插件集冒烟：`MinimalPlugins + LogPlugin + StatesPlugin`

## [0.1.0] - 历史版本

支持到 Bevy **0.18.x**（历史版本线，不在本存档内）。
