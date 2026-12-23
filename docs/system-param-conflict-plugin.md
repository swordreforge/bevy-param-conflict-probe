# Bevy 0.20.x 系统参数冲突测试期检测插件 — 设计与后续计划

- 存档版本：`bevy-param-conflict-probe` **0.3.1**（对应 Bevy 0.20.x，最低 0.20.0；`v0.3.0` 为早期存档）
- 目标版本：Bevy 0.20.x（验证环境覆盖 0.20.0 与 0.20.1）
- 其他版本线：`0.1.x` 对应 Bevy 0.18.x（`release/bevy-0.18` / tag `v0.1.0`）；`0.2.x` 对应 Bevy 0.19.x（`release/bevy-0.19` / tag `v0.2.0`）；见 `docs/versioning.md`
- 状态：**P0、P1 已完成**（P1 的真实项目项用 `MinimalPlugins + LogPlugin + StatesPlugin` 冒烟验证，
  已在 0.18 / 0.19 / 0.20 三条线上用外部真实项目验证），23 个测试全部通过
- 代码位置：
  - `Cargo.toml`
  - `src/lib.rs`（插件与扫描实现）
  - `tests/probe.rs`（验证测试）
  - `CHANGELOG.md`、`README.md`、`docs/versioning.md`（版本与存档说明）

> 0.20.x 适配点：`SystemParam::init_access` 使用 `SystemAccess`、`System::initialize`
> 返回 `SystemAccess`、`SystemParam::get_param` 返回
> `Result<Self::Item, SystemParamValidationError>`、observer 测试使用 `On<Add<A>>`；
> Render Extract 上下文 panic 的资源路径为 `bevy_extract::extract_plugin::MainWorld`
> （0.18/0.19 为 `bevy_render::MainWorld`）；核心扫描逻辑与 0.18 / 0.19 版一致，详见 `docs/versioning.md`。

## 1. 背景

Bevy 的系统参数冲突（`error[B0001]`、`error[B0002]`）发生在 schedule 初始化阶段：
Bevy 在运行一个 schedule 的任何系统之前，会先初始化该 schedule 的全部系统，
由 `SystemParam::init_access` 发现冲突并直接 panic。

典型触发条件：

- `Query<&mut T>` 与 `Query<&T>` 出现在同一个系统里且没有用 `Without<T>` 或 `ParamSet` 区分开（B0001）
- `ResMut<T>` 与 `Res<T>`、或两个 `ResMut<T>` 出现在同一个系统里（B0002）
- `NonSend` / `NonSendMut` 的重复访问冲突（B0002）
- 带过滤条件的资源访问参数冲突（B0002）
- 嵌套 `#[derive(SystemParam)]` 内部参数之间的冲突

直接后果：

1. 第一个冲突就 panic，同一次运行里看不到其他系统的问题；
2. panic 发生在 schedule 初始化时，该 schedule 里的业务系统一个都不会执行；
3. 测试里的堆栈和输出通常只指向 panic 文案，不方便一次修完。

因此**不能**把检测逻辑写成 `Update` / `Startup` 里的普通系统——它所在的 schedule 在运行它之前就已经初始化失败。

## 2. 方案

扫描通过两个入口触发，并按 world 用 schedule 结构指纹去重：

1. **`Plugin::finish`**：在 `App::run()` 或显式 `app.finish()` 时扫描所有 app world
   （主世界 + 子 App），包括各 world 的 `Main`，报告带 app 标签；
2. **启动阶段扫描**：在 `MainScheduleOrder.startup_labels` 的 **索引 0** 插入独立 schedule
   `ParamConflictScan`，其中只有一个独占系统 `scan_system(&mut World)`。
   用于测试只调用 `app.update()`（不调用 `finish()`）的情况，保证排在 `StateTransition`、
   `PreStartup` 等所有启动 schedule 之前。

扫描系统遍历 `Schedules` 资源中的 schedule（按配置的 `ScanScope` 过滤），逐个系统、逐个
run condition 调用 `System::initialize`，并用 `catch_unwind` 隔离 panic：

1. 所有 B0001/B0002 冲突一次性收集，汇总后统一失败；
2. 正常无冲突时应用行为不变，正常进入后续 startup / update；
3. 使用独立 panic hook 在捕获期间记录源码位置并抑制默认 panic 噪声，非扫描线程的 panic 原样转发；
4. 非 B0001/B0002 的初始化 panic 单独归类为 `other_init_panics`，只做诊断，不会导致硬失败；
5. 未被扫描路径覆盖的 B0001/B0002 panic（observer、`run_system`、`SystemState::new` 等）
   由 panic hook 兜底记录到全局列表，并额外打印一行明确提示。

### 2.1 关键流程

```text
App::run() / app.finish()
  -> ParamConflictPlugin::finish
       -> 遍历 Main + 各子 App world（按标签排序）
            -> ensure_scan_with(world, app_label, scope)
                 -> 计算该 world 的 schedule 结构指纹（含 scope）
                 -> 已扫描且指纹未变: 复用 ParamConflictReport，跳过
                 -> 否则扫描该 world 全部 schedule（含 Main）
       -> 汇总所有 world 的 B0001/B0002: 按配置格式输出（Text/JSON，可写 log/tracing）并 panic
       -> 只有 other_init_panics: 按配置输出诊断，不失败

app.update()（没有调用 finish 的测试路径）
  -> Main::run_main
       -> 启动阶段按 MainScheduleOrder.startup_labels 顺序执行
            -> ParamConflictScan（索引 0，最先执行）
                 -> ensure_scan_with(main_world, "Main", scope)
                      -> finish 已扫描且指纹未变: 直接跳过
                      -> 否则扫描主世界除 ParamConflictScan 外的所有 schedule
                 -> 有 B0001/B0002: 输出报告并 panic，后续 startup/update 系统都不会执行
                 -> 否则继续
            -> [StateTransition] -> PreStartup -> Startup -> PostStartup
            -> First -> PreUpdate -> RunFixedMainLoop -> Update -> ...
```

未被上述路径覆盖的 B0001/B0002：

```text
observer 注册/flush、world.run_system、SystemState::new、之后动态 run 的 schedule ...
  -> panic 发生
       -> panic hook 识别 error[B0001]/error[B0002]，打印“outside scanned schedules”提示
       -> 记录到全局 fallback 列表（uncaught_param_conflicts / take_uncaught_param_conflicts）
       -> 原样转发给之前的 hook（panic 行为不变）
```

### 2.2 使用的 Bevy 0.20 公开 API

| 用途 | API |
| --- | --- |
| 调整启动阶段顺序 | `bevy_app::MainScheduleOrder::startup_labels`（插入索引 0） |
| `finish` 钩子 / 子 App 遍历 | `bevy_app::Plugin::finish`、`App::sub_apps_mut()`、`SubApps` 公开字段 |
| 遍历所有 schedule | `Schedules::iter_mut()`、`World::resource_scope::<Schedules, _>` |
| 访问 schedule 中的系统 | `Schedule::graph_mut().systems`（`Systems::iter`、`get_mut`、`get_conditions_mut`） |
| 访问 system set 条件 | `Schedule::graph_mut().system_sets`（`iter`、`get_conditions_mut`） |
| 初始化系统/条件 | `System::initialize(&mut World) -> SystemAccess` |
| 隔离 panic | `std::panic::catch_unwind` + `AssertUnwindSafe` |
| 识别冲突类型 | panic 消息包含 `error[B0001]` / `error[B0002]` |
| 判断 debug feature | `bevy_utils::prelude::DebugName::type_name::<u8>()` 是否返回占位文案 |

### 2.3 去重机制

每个 world 有独立的 `ScanState`，记录上次扫描的 schedule 结构指纹；指纹包含：

- 每个 schedule 的 label（Debug 格式，按 scope 过滤后）
- 系统名与顺序（排序后，按 scope 过滤后）
- 每个系统的 run condition 名称（按 scope 过滤后）
- 每个 system set 的 run condition 名称（按 scope 过滤后）
- 当前 `ScanScope` 配置

以下 schedule 不参与指纹：

- `ParamConflictScan`：运行期间会被 `World::schedule_scope` 临时移出 `Schedules`，且自身永远不扫描
- `Main`：运行 `Main` 时它也会被临时移出 `Schedules`；`Main` 由 `finish` 和显式 helper 在存在时扫描

因此：

- `finish()` 扫描过后，首次 startup 扫描若指纹未变会跳过；
- `finish()` 之后、首次 `update()` 之前新增系统会改变指纹，startup 扫描会重新执行并捕获新冲突；
- 显式调用 `assert_no_param_conflicts` / `scan_app` / `scan_all_apps` 也使用同一套缓存，避免重复初始化。

### 2.4 原型公共接口（`src/lib.rs`）

- `ParamConflictPlugin`
  - `report_other_init_panics: bool`（默认 `true`）：输出非 B0001/B0002 初始化 panic 的诊断段落；
    无论该值为多少，这类 panic 都不会导致硬失败
  - `scope: ScanScope`（默认全扫）：schedule / 系统过滤
  - `format: ReportFormat`（`Text` / `Json`，默认 `Text`）：插件输出格式
  - `log_reports: bool`（默认 `false`）：额外通过 `log` crate 发出报告（冲突用 `error!`，
    仅其他初始化 panic 用 `warn!`）；开启 Cargo feature `tracing` 时同时发 `tracing` 事件
  - 只要存在 B0001/B0002 冲突，插件始终输出报告并 panic，不会让业务 schedule 继续执行
  - 非 panic 的报告模式只通过 `scan_world*` / `scan_app` / `scan_all_apps` 提供
- `ScanScope`
  - `include_schedules: Option<Vec<String>>` / `exclude_schedules: Vec<String>`：按 schedule label 的 Debug 字符串精确匹配
  - `include_systems: Option<Vec<String>>` / `exclude_systems: Vec<String>`：按系统/条件完整名的子串匹配
  - `ScanScope::all()` 返回默认全扫
- `ReportFormat`：`Text` / `Json`
- `ParamConflictReport`（Resource）
  - `app: String`：`"Main"`、子 App 标签（如 `"RenderApp"`）或 `"<world>"`
  - `conflicts: Vec<ParamConflict>`：仅 B0001/B0002，硬失败项
  - `other_init_panics: Vec<OtherInitPanic>`：其他初始化 panic，仅诊断
  - `scanned_schedules: Vec<String>`、`warnings: Vec<String>`（如未开 `debug` feature 的提示）
  - `is_clean()`：`conflicts` 为空（不检查 `other_init_panics`）
  - `has_other_init_panics()`、`param_conflicts()`
  - `format_report()`、`format_with(format, include_other_panics)`、`to_json()`
- `ParamConflict`
  - `schedule`、`system`、`target: ConflictTarget`
  - `code: &'static str`（固定为 `"error[B0001]"` 或 `"error[B0002]"`）
  - `message`、`location`
- `OtherInitPanic`：`schedule`、`system`、`target`、`message`、`location`
- `ConflictTarget`：`System` / `SystemCondition` / `SetCondition`
- `UncaughtParamConflict`：`code`、`message`、`location`、`thread`
- `scan_world(&mut World) -> ParamConflictReport`
  - 默认 scope 强制扫描，不 panic、不写扫描缓存；`app` 为 `"<world>"`
- `scan_world_with_scope(&mut World, &ScanScope) -> ParamConflictReport`
  - 自定义 scope 强制扫描
- `scan_app(&mut App) -> ParamConflictReport`
  - 扫描主 App 的 world（沿用插件配置的 scope），不 panic；相同指纹时复用缓存
- `scan_all_apps(&mut App) -> Vec<ParamConflictReport>`
  - 扫描主 App + 所有子 App world，不 panic
- `assert_no_param_conflicts(&mut App)`
  - 测试断言 helper：扫描（或复用）所有 app world、打印报告；
    任一 world 存在 B0001/B0002 即 panic；`other_init_panics` 与 warnings 只打印不失败；
    panic 发生在系统之外，不经过 Bevy error handler
- `uncaught_param_conflicts() -> Vec<UncaughtParamConflict>`
- `take_uncaught_param_conflicts() -> Vec<UncaughtParamConflict>`
- `clear_uncaught_param_conflicts()`
  - fallback 列表读取 / 取出并清空 / 清空；三个函数都会确保 panic hook 已安装
- `system_names_enabled() -> bool`：检测 Bevy `debug` feature 是否开启

### 2.5 使用方式

方式 A：插件模式（推荐用于 `app.run()` 或完整生命周期测试）

```rust
use bevy_param_conflict_probe::{ParamConflictPlugin, ScanScope, ReportFormat};

let mut app = App::new();
app.add_plugins(ParamConflictPlugin {
    scope: ScanScope {
        exclude_schedules: vec!["RenderInternal".into()],
        exclude_systems: vec!["third_party::".into()],
        ..ScanScope::default()
    },
    format: ReportFormat::Text,
    log_reports: true,
    ..ParamConflictPlugin::default()
})
.init_resource::<Counter>()
.add_systems(Update, (ok_system, bad_system));

app.update(); // 无 finish 时由 ParamConflictScan 捕获；有 finish 时更早失败
```

方式 B：显式断言模式（不依赖插件，也不依赖系统内 panic）

```rust
use bevy_param_conflict_probe::assert_no_param_conflicts;

let mut app = App::new();
app.init_resource::<Counter>()
    .add_systems(Update, (ok_system, bad_system));

assert_no_param_conflicts(&mut app); // 有 B0001/B0002 时直接断言失败，并留下 ParamConflictReport
app.update();
```

方式 C：只收集报告，不失败

```rust
use bevy_param_conflict_probe::{scan_all_apps, scan_app, scan_world};

let report = scan_app(&mut app);
let reports = scan_all_apps(&mut app);          // 含子 App 标签
let json = report.to_json();
// 注意：存在冲突时不要继续运行 app；真实初始化仍会 panic，且系统可能处于半初始化状态
```

方式 D：检查未被扫描路径覆盖的冲突（observer / `run_system` / `SystemState::new` 等）

```rust
use bevy_param_conflict_probe::{clear_uncaught_param_conflicts, take_uncaught_param_conflicts};

clear_uncaught_param_conflicts();
// ... 触发 observer / run_system / SystemState::new 的代码 ...
let uncaught = take_uncaught_param_conflicts(); // Vec<UncaughtParamConflict>
```

依赖要求：

- 运行依赖：
  - `bevy_app = "0.20.0"`（最低 0.20.0，兼容 0.20.x）
  - `bevy_ecs = { version = "0.20.0", features = ["debug", "multi_threaded"] }`
  - `bevy_utils = "0.20.0"`（探测 debug feature）
  - `log = "0.4"`
  - 可选：Cargo feature `tracing`（启用后报告同时发 `tracing` 事件）
  - **必须开启 `debug` feature**，否则系统名与冲突类型名会显示为
    `<Enable the debug feature to see the name>`；插件 build 时会打印明确 warning，
    报告 `warnings` 字段也会包含提示。
- 测试/验证额外使用（仅 dev-dependencies）：
  - `bevy = { version = "0.20.0", default-features = false, features = ["bevy_state", "bevy_log", "multi_threaded", "std"] }`
  - `bevy_state = "0.20.0"`、`serde_json = "1"`

## 3. 当前验证结果

`cargo test --offline` 共 23 个测试全部通过；`cargo test --offline --features tracing` 同样 23 个全部通过。

### 3.1 基础与 P0 测试（1–12）

1. `reports_all_conflicts_in_one_run_without_running_systems`
   - `Update` 中的查询冲突 B0001 与资源冲突 B0002 一次全部报告；失败后业务系统不执行
2. `clean_app_runs_and_local_state_survives_scan`
   - 无冲突时正常执行；连续两次 `update` 后 `Local` 计数为 1、2
3. `detects_conflicts_in_startup_and_custom_schedules`
   - `Startup` 与自定义 schedule 中的冲突均可扫描到
4. `valid_param_patterns_are_not_flagged_and_more_conflicts_are`
   - 合法写法不误报：`Without<T>`、`ParamSet`、不同组件 `&mut`、重复读 `Res`、多个 `Commands`
   - 覆盖 `Query<&mut A>` 双写 B0001、`NonSendMut`/`NonSend` B0002
5. `deterministic_report_order`
   - 报告按 `(schedule, system, target)` 排序，多次运行一致
6. `scan_world_can_be_used_without_plugin`
   - 直接对 `World` 扫描并取得报告与 panic 位置
7. `assert_helper_scans_and_fails_without_plugin`
   - helper 可扫描干净 app 并让其继续运行；有冲突时在系统之外 panic，业务未执行
8. `finish_scan_covers_main_schedule`
   - `finish()` 可发现 `Main` schedule 中的冲突
9. `app_run_flow_reports_conflicts_from_finish_scan`
   - `App::run()` 默认 runner 通过 `finish()` 捕获冲突并报告
10. `finish_scan_is_not_repeated_at_startup`
    - `finish()` 后首次 `update()` 的 startup 扫描按指纹跳过
11. `systems_added_after_finish_are_scanned_at_startup`
    - `finish()` 后、首次 `update()` 前新增冲突系统会改变指纹并触发 startup 重扫
12. `other_init_panics_are_separate_from_param_conflicts`
    - 自定义 `SystemParam` 非冲突 panic 进入 `other_init_panics`，不导致 helper 失败

### 3.2 P1 与实机验证测试（13–23）

13. `scan_scope_filters_schedules_and_systems`
    - 验证 `exclude_schedules` / `exclude_systems` / `include_schedules` / `include_systems`
    - 验证插件 `ScanConfig` 中的 scope 会被 `scan_app` 使用
14. `json_report_is_valid_and_escaped`
    - `to_json()` 可被 `serde_json` 解析，字段正确
    - 引号、换行、反斜杠、制表符转义正确
    - 插件 `ReportFormat::Json` 的 panic 消息是合法 JSON
15. `sub_app_conflicts_are_scanned_and_labeled`
    - `finish()` 扫描子 App（`RenderApp`），报告 `app == "RenderApp"`
    - `assert_no_param_conflicts` / `scan_all_apps` 覆盖主 App + 子 App
16. `nested_derived_system_param_conflict_is_detected`
    - 嵌套 `#[derive(SystemParam)]` 内查询冲突被识别为 B0001
17. `state_on_enter_schedule_conflicts_are_scanned`
    - 即使 `StatesPlugin` 先于本插件添加，`ParamConflictScan` 仍在启动索引 0；
      `OnEnter(GameState::Menu)` schedule 中的冲突被扫描到
18. `fallback_hook_records_run_system_and_system_state_conflicts`
    - `world.run_system` 冲突被 fallback hook 记录（B0002 + 位置）
    - `SystemState::new` 冲突被 fallback hook 记录（B0001 + 位置）
19. `fallback_hook_records_observer_conflict`
    - observer 系统初始化冲突被 fallback hook 记录（B0001）
20. `system_names_enabled_in_test_build`
    - 当前测试构建下 `debug` feature 生效
21. `minimal_plugins_smoke_with_real_bevy_plugin_set`
    - 使用真实 Bevy 插件组合：`MinimalPlugins`（TaskPool/FrameCount/Time/ScheduleRunner）
      + `LogPlugin` + `StatesPlugin`，并开启 `log_reports`
    - 无冲突、无 `other_init_panics`，Bevy 自身系统未被误报；
      `Startup`、`OnEnter(Menu)`、`Update` 正常执行；扫描覆盖 `Update` 与 `OnEnter` schedule
22. `version_metadata_matches_bevy_020_archive_line`
    - 校验 `PROBE_VERSION == "0.3.1"`、`SUPPORTED_BEVY_MINOR == "0.20"`，
      确保存档版本与 Bevy 兼容线一致
23. `extract_mainworld_panic_is_not_reported_as_init_panic`
    - 模拟 Bevy `Extract<...>` 参数在提取上下文外初始化时的
      `bevy_extract::extract_plugin::MainWorld` 缺失 panic，确认不会进入 `other_init_panics`
      （判定条件同时兼容 0.18/0.19 的 `bevy_render::MainWorld`）

### 3.3 外部真实项目验证

- **0.20 线（0.3.1）**：
  - `jbehadev/bluerush`（Bevy **0.20.0**，Cargo.lock 固定）：15 个 schedule，0 冲突 / 0 噪声；
    `ParamConflictPlugin::default() + finish() + scan_all_apps` 下 Main 与 RenderExtractApp 均干净；
    注入 `Query<&mut Transform>` + `Query<&Transform>` 的 `Update` 系统后立即报告 B0001
  - `Min3r0/washing-monastic`（Bevy 0.20.1）：23 个 schedule，0 冲突 / 0 噪声
  - `edbfi/icarus-bevy`（Bevy 0.20.1，headless server）：8 个 schedule，0 冲突 / 0 噪声
- **0.19 线（0.2.0）**：`swordreforge/bevy-narcissu`（Bevy 0.19.0，27 个 schedule + RenderExtractApp）
  与 `bevy_n3ri_os`（Bevy 0.19.1，默认与 `embed-assets` 两种模式各 15 个 schedule）均
  0 冲突、0 `other_init_panics`。
- **0.18 线（0.1.0）**：4 个 Bevy 0.18.x 外部项目（bevy-2d-pixelperfect、Dead-Angle、baogames、
  castle-fight）均 0 冲突、0 误报；在 pixel perfect 2D 中临时注入 `Query<&mut Transform>` +
  `Query<&Transform>` 的 `Update` 系统后，`finish()` 阶段立即报告 B0001 并定位到 schedule/system。

详细记录见 `docs/real-project-validation.md`。

报告输出示例：

```text
system parameter conflict scan [app `Main`]: 2 param conflict(s) (B0001/B0002) across 5 schedule(s)
  [error[B0001]] schedule `Update` / system `probe::conflicting_queries`
      error[B0001]: Query<&A> in system probe::conflicting_queries accesses component(s) A ...
      at .../bevy_ecs-0.20.1/src/query/state.rs:216:13
  [error[B0002]] schedule `Update` / system `probe::conflicting_resources`
      error[B0002]: Res<probe::Counter> in system probe::conflicting_resources conflicts with a previous system parameter...
      at .../bevy_ecs-0.20.1/src/system/system_param.rs:701:13
```

fallback hook 输出示例：

```text
[param-conflict-probe] uncaught system parameter conflict (error[B0001]) outside scanned schedules at .../bevy_ecs-0.20.1/src/query/state.rs:216:13: error[B0001]: Query<&A> in system ...
```

## 4. 准确度评估

### 4.1 已有信心部分

- **冲突判定规则与 Bevy 一致**：直接调用 Bevy 自己的 `System::initialize` / `init_access`，
  不自行模拟访问冲突规则。
- **测试期核心场景覆盖**：
  - 首次 `update()` 前已加入 `Schedules` 的主世界 schedule（含 `Startup`、`OnEnter(...)`、自定义 schedule）
  - `finish()` 路径覆盖主世界 + 子 App 世界的全部 schedule（含 `Main`）
  - 嵌套 `#[derive(SystemParam)]`、查询/资源/NonSend 冲突均验证
- **硬失败只针对 B0001/B0002**：其他初始化 panic 单独归类，不产生假阳性失败。
- **插件模式不会带着冲突继续运行**：发现参数冲突立即打印并 panic。
- **未扫描路径有记录兜底**：observer、`run_system`、`SystemState::new` 触发的 B0001/B0002
  会出现在 fallback 列表并打印额外提示。
- **配置与报告可用**：scope 过滤、Text/JSON、`log`/可选 `tracing`、子 App 标签均可用。
- **真实插件集初步验证**：`MinimalPlugins + LogPlugin + StatesPlugin` 下无误报、无初始化副作用。

### 4.2 残留风险与限制

1. **每个系统只报第一个冲突**
   - 同一系统内 `init_access` 在第一个冲突处即 panic，后续参数不再检查。
   - 公开 API 无法绕过；跨系统可全部收集。

2. **双层初始化**
   - 手动逐个 `initialize` 不会清空 `Systems::uninit`，之后 schedule 首次正常运行还会再初始化一次。
   - 已测试内置 `FunctionSystem` 幂等；自定义 `System` / `SystemParam` 不保证幂等，需要留意。

3. **覆盖缺口**
   - 不调用 `finish()` 且存在子 App 时，startup 扫描只覆盖主世界；子 App 需要 `finish()`、
     `assert_no_param_conflicts` 或 `scan_all_apps`。
   - 首次 `update()` 之后动态添加的系统不会自动重新扫描（需要手动 `scan_app` / helper）。
   - `run_system` / observer / `SystemState::new` 只能靠 fallback hook 记录，不会提前阻止 panic，
     也不提供 schedule 上下文（仅有 panic 消息、位置、线程）。
   - 系统内部临时创建的 `SystemState::new` 在调度器异常处理捕获路径下（如多线程 executor 的
     error handler 处理 panic）可能不会继续向外传播到 panic hook；目前验证的是直接调用路径。
   - fallback 列表是进程全局的，并行测试同时触发/清空会互相影响；测试里应串行或按内容过滤。

4. **指纹不包含 `Main`**
   - 为了避开 `Main` 运行期间被 `schedule_scope` 临时移出 `Schedules` 的问题，指纹忽略 `Main`。
   - `finish()` 之后仅向 `Main` 新增系统时，首次 startup 扫描不会因指纹变化而重扫；
     `Main` 真正初始化时仍会由 Bevy 自己 panic。极端场景可显式调用 `assert_no_param_conflicts`。

5. **冲突分类依赖 panic 文案**
   - 通过匹配 `error[B0001]` / `error[B0002]` 分类，扫描与 fallback hook 都依赖它。
   - Bevy 小版本修改文案会导致分类失效；升级 Bevy 版本需要回归测试。

6. **自定义 `FallbackErrorHandler` 影响插件失败方式**
   - 插件模式下，扫描系统内的 panic 会走 Bevy error handler；若设置为 `warn`/`ignore`，
     失败 panic 可能被吞。推荐同时使用 `assert_no_param_conflicts` 或断言 `ParamConflictReport`。

7. **全局 panic hook 副作用**
   - 仅首次安装一层 hook；其他代码之后替换 hook 可能丢失位置记录与 fallback 记录，
     但 `catch_unwind` 的扫描捕获仍有效（消息来自 payload）。
   - 我们的汇总 panic 通过线程局部 `SUPPRESS_FALLBACK` 避免被 fallback 重复记录。

8. **`scan_world` / `scan_app` / `scan_all_apps` 报告模式不能继续跑 App**
   - 有冲突时继续运行真实 schedule 仍会 panic，且被捕获 panic 的系统可能处于半初始化状态。
   - 报告模式只用于收集、断言或调试；插件模式负责 fail-fast。

9. **完整 `DefaultPlugins` 尚未实测**
   - 目前真实插件集冒烟只覆盖 `MinimalPlugins + LogPlugin + StatesPlugin`。
   - 渲染子 App、窗口、音频等完整默认 feature 环境需要在实际项目中再跑一轮确认误报/副作用。

## 5. 后续工作建议

### P0：已完成

- [x] `assert_no_param_conflicts(&mut App)` 测试 Harness
- [x] `Plugin::finish` 提前扫描 + 指纹去重，覆盖 `Main` 与 `App::run()` 流程
- [x] 只把 B0001/B0002 作为硬失败，其他初始化 panic 单独归入 `other_init_panics`
- [x] 插件模式发现参数冲突后不继续执行业务；非 panic 收集仅通过扫描函数提供

### P1：已完成

- [x] 扫描子 App world，并把子 App 标签带入报告（`finish` / helper / `scan_all_apps`）
- [x] panic hook 兜底捕获未扫描路径的 B0001/B0002（observer / `run_system` / `SystemState::new`），
      记录位置与线程并输出明确提示
- [x] 扫描范围配置 `ScanScope`（schedule 白/黑名单 + 系统名子串包含/排除）
- [x] 报告支持 Text / JSON 输出，并可接入 `log` 与可选 feature `tracing`
- [x] 测试矩阵补齐：嵌套 `#[derive(SystemParam)]`、observer、`run_system`、子 App、
      states `OnEnter`
- [x] 真实 Bevy 插件组合冒烟：`MinimalPlugins + LogPlugin + StatesPlugin`
      （完整 `DefaultPlugins` / 渲染环境仍待真实项目验证）
- [x] 未开启 `bevy_ecs/debug` 时：插件 build 打印 warning，报告 `warnings` 字段包含提示

### P2：长期方案

1. 在真实 Bevy 项目（完整 `DefaultPlugins`、真实插件集、渲染子 App）上跑一轮，
   统计误报、漏报和初始化副作用，并据此调整默认 `ScanScope`（例如跳过特定内部 schedule）。
2. 调研在多线程 executor 的 error handler 捕获路径下，fallback hook 对
   `SystemState::new` / 动态运行冲突的覆盖情况；必要时补充 `FallbackErrorHandler` 包装方案。
3. 推动 Bevy 上游提供非 panic 的冲突校验，或允许逐系统初始化而不提前清空 `uninit`，
   从根本上消除双层初始化与半初始化状态问题。
4. 跨系统歧义（ambiguity）作为独立检测项处理：
   - `ScheduleBuildSettings { ambiguity_detection: LogLevel::Error, .. }`
   - 或读取 `schedule.graph().conflicting_systems()`
   - 不要和 B0001/B0002 系统参数冲突混为一类。

## 6. 结论

P0 + P1 完成后，插件已具备：主世界与子 App 覆盖、`finish`/startup 双入口与去重、
显式断言 helper、B0001/B0002 与普通初始化 panic 分类、scope 过滤、Text/JSON 报告、
`log`/可选 `tracing` 接入、未扫描路径的 fallback 记录，以及 debug feature 缺失提示。

下一步是在完整 Bevy 默认 feature 的真实项目中验证，并补齐 P2 中的长期方案。
