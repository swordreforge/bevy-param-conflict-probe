# bevy-param-conflict-probe

Bevy 系统参数冲突（`error[B0001]` / `error[B0002]`）的测试期检测插件。

当前分支存档：**`bevy-param-conflict-probe` 0.3.1 — 支持 Bevy 0.20.x（最低 0.20.0）**。

## 版本兼容矩阵

| 检测插件版本 | 支持 Bevy 版本 | 存档位置 |
| --- | --- | --- |
| 0.1.x | 0.18.x（最低 0.18.0） | 分支 `release/bevy-0.18`，tag `v0.1.0` |
| 0.2.x | 0.19.x（最低 0.19.0） | 分支 `release/bevy-0.19`，tag `v0.2.0` |
| **0.3.x** | **0.20.x**（最低 0.20.0） | 当前分支 `release/bevy-0.20`，tag `v0.3.1`（`v0.3.0` 为早期存档） |

版本约定：**一个检测插件版本只支持一个 Bevy 次版本序列**，不尝试在同一个 crate 里用 feature
兼容多个 Bevy 版本（Cargo 也无法按 feature 切换依赖版本）。按 Bevy 次版本分线存档，
通过版本号即可判断适配的 Bevy 版本。

## 快速使用

```toml
[dependencies]
bevy-param-conflict-probe = { path = "../bevy-quick-panic-test" }
# 或按存档 tag（Bevy 0.20.x）：
# bevy-param-conflict-probe = { git = "…", tag = "v0.3.1" }
```

```rust
use bevy_param_conflict_probe::ParamConflictPlugin;

let mut app = App::new();
app.add_plugins(ParamConflictPlugin::default())
    .add_systems(Update, my_systems);

app.update(); // B0001/B0002 一次性汇总报告并失败
```

也可以不装插件，显式断言：

```rust
use bevy_param_conflict_probe::assert_no_param_conflicts;

assert_no_param_conflicts(&mut app);
```

## 文档

- 设计与后续计划：`docs/system-param-conflict-plugin.md`
- 版本/存档策略：`docs/versioning.md`
- 外部真实项目验证记录：`docs/real-project-validation.md`
- 变更记录：`CHANGELOG.md`

## 运行测试

```bash
cargo test --offline
cargo test --offline --features tracing
```
