# 版本与存档策略

## 目标

Bevy 每个次版本都有破坏性 API 变化，Rust/Cargo 无法在同一个 crate 版本里按 feature 切换
`bevy` 依赖版本。因此采用**按 Bevy 次版本分线存档**的方式：

- 一个检测插件版本只支持一个 Bevy 次版本序列；
- 版本号本身即可判断适配的 Bevy 版本；
- 旧版本线保持只读存档，不再反向兼容新 Bevy。

## 当前映射

| 检测插件版本 | 支持 Bevy | 存档 | 状态 |
| --- | --- | --- | --- |
| 0.1.x | 0.18.x（最低 0.18.0） | 分支 `release/bevy-0.18`，tag `v0.1.0` | 已存档，含外部真实项目验证 |
| 0.2.x | 0.19.x（最低 0.19.0） | 分支 `release/bevy-0.19`，tag `v0.2.0` | 已存档，含外部真实项目验证 |
| **0.3.x** | **0.20.x**（最低 0.20.0） | 分支 `release/bevy-0.20`，tag `v0.3.1`（`v0.3.0` 早期存档） | 当前分支，含外部真实项目验证与 Extract 噪声修复 |

> 命名规律：插件 minor 与 Bevy minor 不是数值相等，而是逐条版本线对应；
> 以本表 / `CHANGELOG.md` 为准。

## 存档操作约定

- 每个发布存档打 tag：`v0.1.0`（Bevy 0.18.x）、`v0.2.0`（Bevy 0.19.x）、
  `v0.3.1`（Bevy 0.20.x 修复版；`v0.3.0` 保留为早期存档）；
- 历史存档通过 tag / 分支取出：

  ```bash
  git checkout v0.1.0   # Bevy 0.18.x
  git checkout v0.2.0   # Bevy 0.19.x
  git checkout v0.3.1   # Bevy 0.20.x（推荐）
  git checkout v0.3.0   # Bevy 0.20.x 早期存档
  ```

- 新 Bevy 次版本线：拉新分支/新 crate 版本，升级依赖与 API 后重新跑完整测试，再打新 tag；
  不要覆盖已有 tag；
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

# Bevy 0.19.x
bevy-param-conflict-probe = { git = "…", tag = "v0.2.0" }

# Bevy 0.20.x
bevy-param-conflict-probe = { git = "…", tag = "v0.3.1" }
```

本地开发或测试可直接使用 path 依赖。检测库自身只依赖 `bevy_app` / `bevy_ecs` / `bevy_utils` / `log`，
不会额外引入 `bevy` 默认 feature；`bevy`、`bevy_state`、`serde_json` 仅作为 dev-dependencies 用于测试。

## 不同 Bevy 版本线的代码差异

核心扫描逻辑在 0.18 → 0.20 保持一致（`ScheduleGraph::systems`、`Schedules::iter_mut`、
`System::initialize`、`Plugin::finish`、`MainScheduleOrder` 等公开 API 形态基本一致）。
主要适配点：

| 项目 | 0.18.x（0.1.x） | 0.19.x（0.2.x） | 0.20.x（0.3.x） |
| --- | --- | --- | --- |
| `SystemParam::init_access` 访问集参数 | `FilteredAccessSet` | `FilteredAccessSet` | `SystemAccess` |
| `System::initialize` 返回值 | `FilteredAccessSet` | `FilteredAccessSet` | `SystemAccess` |
| `SystemParam::get_param` 返回 | `Self::Item` | `Result<Self::Item, SystemParamValidationError>` | `Result<Self::Item, SystemParamValidationError>` |
| observer 事件写法（测试） | `On<Add, A>` | `On<Add, A>` | `On<Add<A>>` |
| Extract 上下文资源路径 | `bevy_render::MainWorld` | `bevy_render::MainWorld` | `bevy_extract::extract_plugin::MainWorld` |

插件库本身不实现 `SystemParam`，因此 `init_access` / `get_param` 的差异只影响测试里的自定义
`SystemParam`。Render Extract 上下文 panic 的过滤在 0.3.1 中改为按 `Requested resource` +
`MainWorld` + `does not exist` 判断，覆盖三种资源路径。

## 主分支与后续版本流程

- **`main` 永远指向最新稳定支持的 Bevy 版本线**（当前为 `0.3.1` / Bevy 0.20.x）。
  不通过改写历史来更新 `main`：当前 `release/bevy-0.20` 是 `main` 的线性后继，
  发布时直接把 `main` fast-forward 到该版本即可。
- **每个 Bevy 次版本一条维护分支**：`release/bevy-0.18`（0.1.x）、`release/bevy-0.19`（0.2.x）、
  `release/bevy-0.20`（0.3.x）。旧版本线只做必要 backport 修复（如 `0.3.2`），语义化标签只增不改。
- **Bevy 发布新次版本时**（例如 0.21）：
  1. 从当前 `main` 拉出开发分支 `release/bevy-0.21`；
  2. 修改 `Cargo.toml` 版本为下一个 crate minor（如 `0.4.0`）与 Bevy 依赖版本，适配 API；
  3. 更新 `PROBE_VERSION` / `SUPPORTED_BEVY_MINOR` 测试、文档与真实项目验证记录；
  4. 全量测试通过后打 tag（如 `v0.4.0`）；
  5. 把 `main` fast-forward 到该发布提交（或合并），旧 `release/bevy-0.20` 分支保留；
  6. 推送 `main`、各 `release/*` 分支与全部 tag。
- 不在同一个分支里同时维护多个 Bevy 次版本，也不对已推送的历史做 rebase/force-push。
