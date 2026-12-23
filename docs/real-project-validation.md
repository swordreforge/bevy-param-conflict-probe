# 外部真实项目验证记录（Bevy 0.18.x / 0.19.x / 0.20.x）

## 0.20.x 验证（插件 0.3.1）

验证日期：2026-12-23
验证插件：`bevy-param-conflict-probe` 0.3.1（分支 `release/bevy-0.20`，tag `v0.3.1`）
仓库位置：`/home/swordreforge/projects/` 下各自独立克隆，编译产物保留在各自项目 `target/`

| 项目 | 仓库 | 提交 | Bevy | 依赖 feature | 扫描 schedule 数 | 冲突 | other_init_panics | 结果 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| BlueRush | [jbehadev/bluerush](https://github.com/jbehadev/bluerush)，`/home/swordreforge/projects/bluerush` | `30e7f3c` | **0.20.0**（Cargo.lock 固定） | `bevy = "0.20"` 默认 | 15（Main）+ RenderExtractApp | 0 | 0 | 通过，无噪声 |
| Washing Monastic | [Min3r0/washing-monastic](https://github.com/Min3r0/washing-monastic)，`/home/swordreforge/projects/washing-monastic` | `ab7dcbd` | 0.20.1 | 默认 | 23 | 0 | 0 | 通过，无噪声 |
| icarus-bevy（headless server） | [edbfi/icarus-bevy](https://github.com/edbfi/icarus-bevy)，`/home/swordreforge/projects/icarus-bevy` | `2b1837e` | 0.20.1 | `std, async_executor, multi_threaded, bevy_state, bevy_log` | 8 | 0 | 0 | 通过，无噪声 |

说明：

- **Bevy 0.20.0 兼容性**：BlueRush 的 `Cargo.lock` 固定在 Bevy 0.20.0，检测插件 0.3.0/0.3.1 的
  `bevy_app/bevy_ecs` 依赖声明为 `"0.20.0"`（semver 兼容 0.20.x），可与项目 lock 中的 0.20.0
  统一解析，无重复 bevy_ecs 类型冲突。
- **真实项目暴露的 0.3.0 问题**：在 BlueRush 上使用 `ParamConflictPlugin::default() + app.finish()`
  时，Render 子 App 的 `ExtractSchedule` 中 `Extract<...>` 参数因缺少
  `bevy_extract::extract_plugin::MainWorld` 资源，被记入 **112 条 `other_init_panics`** 噪声
  （不失败，但日志很大）。0.20 的资源路径与 0.18/0.19 的 `bevy_render::MainWorld` 不同，
  0.3.0 原有按字符串匹配的过滤未覆盖到。
- **修复（0.3.1）**：`is_extract_context_panic` 改为判断消息同时包含 `Requested resource`、
  `MainWorld`、`does not exist`，同时覆盖 `bevy_render::MainWorld` 与
  `bevy_extract::extract_plugin::MainWorld`。复测 BlueRush：Main 与 RenderExtractApp 均
  `conflicts=0, other_init_panics=0`，无额外输出。
- **真阳性注入**：在 BlueRush `Update` 中临时加入
  `fn probe_injected_conflict(_a: Query<&mut Transform>, _b: Query<&Transform>) {}`，
  `finish()` 立即 panic 并报告：

  ```text
  system parameter conflict scan [app `Main`]: 1 param conflict(s) (B0001/B0002) across 15 schedule(s)
    [error[B0001]] schedule `Update` / system `BlueRush::probe_injected_conflict`
        error[B0001]: Query<'_, '_, Transform> in system BlueRush::probe_injected_conflict accesses component(s) Transform in a way that conflicts with a previous system parameter...
  ```

- 各项目验证后已还原临时补丁（`Cargo.toml` / `Cargo.lock` / `src/main.rs` 等），`git status` 干净；
  `icarus-bevy` 的临时 `examples/probe_scan.rs` 已删除。

---

## 0.19.x 验证（插件 0.2.0）

验证日期：2026-12-23
验证插件：`bevy-param-conflict-probe` 0.2.0（分支 `release/bevy-0.19`，tag `v0.2.0`）

| 项目 | 仓库/路径 | 提交 | Bevy | 模式 | 扫描 schedule 数 | 冲突 | other_init_panics | 结果 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| bevy-narcissu（视觉小说） | [swordreforge/bevy-narcissu](https://github.com/swordreforge/bevy-narcissu)，`/home/swordreforge/projects/bevy-narcissu` | `854ecf5` | 0.19.0（Cargo.lock 固定） | `examples/minimal` 下 `cargo run`；`scan_app` 与 `finish()+scan_all_apps` | 27（Main）+ RenderExtractApp | 0 | 0 | 通过，无噪声 |
| bevy_n3ri_os（伪 OS 桌面） | `/home/swordreforge/projects/bevy_n3ri_os` | `2a5ba63` | 0.19.1（Cargo.lock） | `examples/minimal` 下 `cargo run -p n3ri-minimal`（默认资源 + `--features embed-assets`） | 15 | 0 | 0 | 通过，两种模式均无冲突/噪声 |

说明：

- **bevy-narcissu**：按提示在 `examples/minimal` 目录下运行（资源位于 `examples/minimal/assets`）。
  使用 `ParamConflictPlugin` 的 `finish()` + `scan_all_apps` 复测 Render 子 App 同样为
  `conflicts=0, other_init_panics=0`，确认 0.18 线的 Render Extract 噪声修复在 0.19 生效。
  覆盖 12 个 `OnEnter/OnExit` 状态 schedule、`Startup/Update/PreUpdate/PostUpdate/FixedMain` 等。
- **bevy_n3ri_os**：代码量较大的真实桌面项目（含 Servo/Live2D/UI/Agent 等插件）。
  直接在其仓库目录内编译运行，默认模式与 `embed-assets`（`bevy_embedded_assets` 0.16）模式
  都扫描到 15 个 schedule，0 冲突、0 初始化噪声。
  本机链接时遇到系统 `libcrypto-awslc` 与 `aws-lc-sys 0.45` 符号不匹配，设置
  `AWS_LC_SYS_USE_SYSTEM=0` 让 `aws-lc-sys` 从源码构建后通过；这是本机环境问题，与项目/插件无关。
- 两个项目验证后均已还原临时补丁（`git checkout -- Cargo.lock examples/minimal/Cargo.toml examples/minimal/src/main.rs`），
  目标目录保留各自项目内的 `target/`，未占用 `/tmp`。

---

## 0.18.x 验证（插件 0.1.0）

验证日期：2026-12-23
验证插件：`bevy-param-conflict-probe` 0.1.0（分支 `release/bevy-0.18`，tag `v0.1.0`）
验证环境：Linux x86_64，Rust nightly 1.102，Intel Arc GPU (Vulkan)，Cargo.lock 解析到 Bevy **0.18.1**

验证方式：把外部项目浅克隆到临时目录，仅添加
`bevy-param-conflict-probe = { path = ".../bevy-quick-panic-test" }`，在 App 构建完成后调用
`scan_app` / `ParamConflictPlugin::default()` + `finish()` + `scan_all_apps`，不修改原项目逻辑、
不启动窗口/游戏循环；记录扫描到的 schedule 数、B0001/B0002 冲突数与 `other_init_panics`。

## 结果汇总

| 项目 | 仓库 | 提交 | Bevy | 扫描 schedule 数 | B0001/B0002 冲突 | other_init_panics | 结果 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| pixel perfect 2D 模板/小游戏 | [Nogbit/bevy-2d-pixelperfect](https://github.com/Nogbit/bevy-2d-pixelperfect) | `ab2b62f` | 0.18.1 | 24（Main） | 0 | 0 | 通过，无误报 |
| Dead-Angle | [clmtdq/Dead-Angle](https://github.com/clmtdq/Dead-Angle) | `5f7e007` | 0.18.1 | 15 | 0 | 0 | 通过，无误报 |
| baogames（多个小游戏合集） | [zzhtl/baogames](https://github.com/zzhtl/baogames) | `50a418c` | 0.18.1 | 21（Main） | 0 | 0 | 通过，无误报 |
| castle-fight（3D + 自定义插件/工作区） | [mariancaruceru/castle-fight](https://github.com/mariancaruceru/castle-fight) | `c5d4ed3` | 0.18.1 | 14 | 0 | 0 | 通过，无误报 |

说明：

- `castle-fight` 仓库的 `rust-toolchain.toml` 固定为 Windows GNU 工具链；在 Linux 上验证时用
  `RUSTUP_TOOLCHAIN=nightly` 覆盖后编译通过，扫描结果正常。
- 上述项目均使用真实 Bevy 插件集（`DefaultPlugins` / `MinimalPlugins` + `StatesPlugin`、
  状态机 `OnEnter/OnExit`、`FixedUpdate`、3D 渲染、自定义 `MaterialPlugin` 等）。

## 真实项目中暴露并修复的问题

在 `pixel perfect 2D` 上使用 `ParamConflictPlugin::default()` 并调用 `app.finish()` 后，
插件扫描到 Render 子 App 的 `ExtractSchedule`，其 `Extract<...>` 参数在 `init_state` 阶段
会查找仅在提取窗口期间临时存在的 `bevy_render::MainWorld` 资源，导致 49 条
`Requested resource bevy_render::MainWorld does not exist` 被记入 `other_init_panics`
（不会让测试失败，但会产生大量噪声日志）。

修复：扫描时识别这类提取上下文 panic（消息同时包含 `bevy_render::MainWorld` 与
`does not exist`），不把它当作应用初始化问题记录。修复后同一项目复测：
Main 与 Render 子 App 均 `conflicts=0, other_init_panics=0`，无额外输出。

对应单元测试：`extract_mainworld_panic_is_not_reported_as_init_panic`。

## 真阳性注入验证

为了确认在真实项目上不仅能“不误报”，也确实能“报出来”，在 `bevy-2d-pixelperfect` 的
`Update` 中临时加入：

```rust
fn probe_injected_conflict(_a: Query<&mut Transform>, _b: Query<&Transform>) {}
```

使用 `ParamConflictPlugin::default()` 时，`app.finish()` 立即 panic，报告为：

```text
system parameter conflict scan [app `Main`]: 1 param conflict(s) (B0001/B0002) across 24 schedule(s)
  [error[B0001]] schedule `Update` / system `pixel_perfect_bevy::probe_injected_conflict`
      error[B0001]: Query<Transform, ()> in system pixel_perfect_bevy::probe_injected_conflict accesses component(s) Transform in a way that conflicts with a previous system parameter...
```

即：真实项目原有代码 0 冲突、0 误报；注入冲突能准确定位到 schedule + 系统 + B0001。

## 复现方式

临时验证目录：`/tmp/opencode/ext-bevy018/`（浅克隆 + 临时打补丁，不提交到外部仓库）。

```bash
# 以 pixel perfect 为例
cd /tmp/opencode/ext-bevy018/bevy-2d-pixelperfect
CARGO_TARGET_DIR=/tmp/opencode/bevy018-target cargo run
```

## 后续建议

- 本修复目前落在 0.18 线（0.1.0）；Bevy 0.20 线的 0.3.0 存档在真实 Render 子 App 上
  也可能出现同样的 `Extract<...>` 噪声，后续如维护 0.3.x 建议同步该修复（或发布 0.3.1）。
- 继续扩大到更多 Bevy 0.18 社区项目，尤其是包含大量 `run_if`、子 App、自定义
  `SystemParam` 的工程，以及可实际运行的 headless 测试。
