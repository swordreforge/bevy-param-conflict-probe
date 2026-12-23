# 版本与存档策略

## 目标

Bevy 每个次版本都有破坏性 API 变化，Rust/Cargo 无法在同一个 crate 版本里按 feature 切换
`bevy` 依赖版本。因此采用**按 Bevy 次版本分线存档**的方式：

- 一个检测插件版本只支持一个 Bevy 次版本序列；
- 版本号本身即可判断适配的 Bevy 版本；
- 旧版本线保持只读存档，不再反向兼容新 Bevy；
- 先从 Bevy 0.18.x 做真实项目测试：0.18 生态覆盖的现有游戏/项目更多。

## 当前映射

| 检测插件版本 | 支持 Bevy | 存档 | 状态 |
| --- | --- | --- | --- |
| **0.1.x** | **0.18.x**（最低 0.18.0） | 分支 `release/bevy-0.18`，tag `v0.1.0` | 当前分支 |
| 0.2.x | —（预留给 0.19.x，如有需要） | — | 未发布 |
| 0.3.x | 0.20.x（最低 0.20.0） | 分支 `main`，tag `v0.3.0` | 已存档 |

> 命名规律：插件 minor 与 Bevy minor 不是数值相等，而是逐条版本线对应；
> 以本表 / `CHANGELOG.md` 为准。

## 存档操作约定

- 每个发布存档打 tag：`v0.1.0`（Bevy 0.18.x）、`v0.3.0`（Bevy 0.20.x）；
- 历史存档通过 tag / 分支取出：

  ```bash
  git checkout v0.1.0   # Bevy 0.18.x
  git checkout v0.3.0   # Bevy 0.20.x
  ```

- 若未来需要 Bevy 0.19 或 0.21 线：拉新分支/新 crate 版本，升级依赖与 API 后重新跑完整测试，
  再打新 tag；不要覆盖已有 tag；
- `Cargo.lock` 随存档一起提交，保证测试环境可复现；
- 兼容声明写在：
  - `Cargo.toml` 的 `version`、`description` 与依赖版本
  - `src/lib.rs` 的 `PROBE_VERSION` / `SUPPORTED_BEVY_MINOR`
  - `README.md` 的兼容矩阵
  - `CHANGELOG.md`

## 消费方式

按 Bevy 版本选择对应检测插件版本：

```toml
# Bevy 0.18.x
bevy-param-conflict-probe = { git = "…", tag = "v0.1.0" }

# Bevy 0.20.x
bevy-param-conflict-probe = { git = "…", tag = "v0.3.0" }
```

本地开发或测试可直接使用 path 依赖。检测库自身只依赖 `bevy_app` / `bevy_ecs` / `bevy_utils` / `log`，
不会额外引入 `bevy` 默认 feature；`bevy`、`bevy_state`、`serde_json` 仅作为 dev-dependencies 用于测试。

## 不同 Bevy 版本线的代码差异

核心扫描逻辑在两个版本线保持一致（Bevy 0.18 → 0.20 的 `ScheduleGraph::systems`、
`Schedules::iter_mut`、`System::initialize`、`Plugin::finish`、`MainScheduleOrder` 等公开 API 形态基本一致）。
主要适配点：

- `SystemParam::init_access`：0.18 使用 `FilteredAccessSet`，0.20 改为 `SystemAccess`
  （仅影响测试里的自定义 `SystemParam` 实现，插件库本身不实现 `SystemParam`）
- `System::initialize` 返回值：0.18 为 `FilteredAccessSet`，0.20 为 `SystemAccess`（插件忽略返回值）
- observer 事件：0.18 为 `On<Add, A>`，0.20 为 `On<Add<A>>`（仅影响测试）
- 其他 0.20 报告/配置能力（`ScanScope`、JSON、fallback hook 等）已在 0.1.0 中同步移植并验证
