use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;

/// Fallback-hook tests share a process-global list, so serialize them.
static FALLBACK_TEST_LOCK: Mutex<()> = Mutex::new(());

use bevy_app::prelude::*;
use bevy_app::{AppLabel, SubApp};
use bevy_ecs::change_detection::Tick;
use bevy_ecs::prelude::*;
use bevy_ecs::query::FilteredAccessSet;
use bevy_ecs::schedule::ScheduleLabel;
use bevy_ecs::system::{
    SystemMeta, SystemParam, SystemParamValidationError, SystemState,
};
use bevy_ecs::world::unsafe_world_cell::UnsafeWorldCell;
use bevy_param_conflict_probe::{
    ConflictTarget, ParamConflict, ParamConflictPlugin, ParamConflictReport, PROBE_VERSION,
    ReportFormat, SUPPORTED_BEVY_MINOR, ScanScope, assert_no_param_conflicts,
    clear_uncaught_param_conflicts, scan_all_apps, scan_app, scan_world, scan_world_with_scope,
    system_names_enabled, take_uncaught_param_conflicts,
};
use bevy_state::app::{AppExtStates, StatesPlugin};
use bevy_state::prelude::{OnEnter, States};

#[derive(Component)]
struct A;

#[derive(Resource, Default)]
struct Counter(u32);

fn ok_system(mut counter: ResMut<Counter>) {
    counter.0 += 1;
}

fn conflicting_queries(_write: Query<&mut A>, _read: Query<&A>) {}

fn conflicting_resources(_write: ResMut<Counter>, _read: Res<Counter>) {}

fn harmless_condition(_counter: Res<Counter>) -> bool {
    true
}

#[test]
fn reports_all_conflicts_in_one_run_without_running_systems() {
    let mut app = App::new();
    app.add_plugins(ParamConflictPlugin::default())
        .init_resource::<Counter>()
        .add_systems(
            Update,
            (
                ok_system,
                conflicting_queries,
                conflicting_resources,
                ok_system.after(conflicting_resources),
            ),
        )
        .add_systems(Startup, ok_system.run_if(harmless_condition));

    // The scan runs before PreStartup, so `app.update()` panics before any
    // startup or update system executes.
    let result = catch_unwind(AssertUnwindSafe(|| app.update()));
    let payload = result.expect_err("plugin should panic on conflicts");
    let message = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("");

    assert!(message.contains("conflicting_queries"), "{message}");
    assert!(message.contains("conflicting_resources"), "{message}");
    assert!(message.contains("error[B0001]"), "{message}");
    assert!(message.contains("error[B0002]"), "{message}");

    let report = app.world().resource::<ParamConflictReport>();
    assert_eq!(report.conflicts.len(), 2, "{report:#?}");
    assert_eq!(
        report
            .conflicts
            .iter()
            .filter(|c| c.code == "error[B0001]")
            .count(),
        1,
        "{report:#?}"
    );
    assert_eq!(
        report
            .conflicts
            .iter()
            .filter(|c| c.code == "error[B0002]")
            .count(),
        1,
        "{report:#?}"
    );
    assert!(
        report
            .conflicts
            .iter()
            .any(|c| c.target == ConflictTarget::System
                && c.system.contains("conflicting_resources"))
    );
    assert_eq!(app.world().resource::<Counter>().0, 0);
}

#[test]
fn clean_app_runs_and_local_state_survives_scan() {
    fn tick(mut local: Local<u32>, mut counter: ResMut<Counter>) {
        *local += 1;
        counter.0 = *local;
    }

    let mut app = App::new();
    app.add_plugins(ParamConflictPlugin::default())
        .init_resource::<Counter>()
        .add_systems(Update, tick);

    app.update();
    assert_eq!(app.world().resource::<Counter>().0, 1);
    app.update();
    assert_eq!(app.world().resource::<Counter>().0, 2);

    let report = app.world().resource::<ParamConflictReport>();
    assert!(report.is_clean(), "{report:#?}");
    assert!(!report.scanned_schedules.is_empty());
}

#[derive(bevy_ecs::schedule::ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
struct CustomSchedule;

#[test]
fn detects_conflicts_in_startup_and_custom_schedules() {
    let mut app = App::new();
    app.add_plugins(ParamConflictPlugin::default())
        .init_resource::<Counter>()
        .add_systems(Startup, conflicting_resources);

    let mut custom = Schedule::new(CustomSchedule);
    custom.add_systems(conflicting_queries);
    app.add_schedule(custom);

    let result = catch_unwind(AssertUnwindSafe(|| app.update()));
    let payload = result.expect_err("plugin should panic on conflicts");
    let message = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("");

    let report = app.world().resource::<ParamConflictReport>();
    assert_eq!(report.conflicts.len(), 2, "{message}\n{report:#?}");
    assert!(report.conflicts.iter().any(|c| c.schedule == "Startup"));
    assert!(report.conflicts.iter().any(|c| c.schedule == "CustomSchedule"));
}

#[derive(Component)]
struct B;

#[derive(Resource, Default)]
struct ReadCounter;

fn valid_disjoint_queries(_write: Query<&mut A>, _read_without: Query<&A, Without<A>>) {}

fn valid_different_components(_a: Query<&mut A>, _b: Query<&mut B>) {}

fn valid_param_set(mut set: ParamSet<(Query<&mut A>, Query<&A>)>) {
    let _ = set.p0();
}

fn valid_reads(_a: Res<ReadCounter>, _b: Res<ReadCounter>) {}

fn valid_commands(_a: Commands, _b: Commands) {}

fn conflicting_component_mut_pair(_a: Query<&mut A>, _b: Query<&mut A>) {}

fn conflicting_non_send(_a: NonSendMut<Counter>, _b: NonSend<Counter>) {}

#[test]
fn valid_param_patterns_are_not_flagged_and_more_conflicts_are() {
    // Valid patterns must scan clean.
    let mut app = App::new();
    app.add_plugins(ParamConflictPlugin::default())
        .init_resource::<ReadCounter>()
        .add_systems(
            Update,
            (
                valid_disjoint_queries,
                valid_different_components,
                valid_param_set,
                valid_reads,
                valid_commands,
            ),
        );
    app.update();
    assert!(
        app.world().resource::<ParamConflictReport>().is_clean(),
        "{:#?}",
        app.world().resource::<ParamConflictReport>()
    );

    // Additional conflict shapes must be flagged.
    let mut app = App::new();
    app.add_plugins(ParamConflictPlugin::default())
        .init_resource::<Counter>()
        .add_systems(
            Update,
            (
                conflicting_component_mut_pair,
                conflicting_non_send,
                valid_param_set,
            ),
        );
    let result = catch_unwind(AssertUnwindSafe(|| app.update()));
    assert!(result.is_err());
    let report = app.world().resource::<ParamConflictReport>();
    assert_eq!(report.conflicts.len(), 2, "{report:#?}");
    assert!(
        report
            .conflicts
            .iter()
            .any(|c| c.system.contains("conflicting_component_mut_pair")
                && c.code == "error[B0001]")
    );
    assert!(
        report
            .conflicts
            .iter()
            .any(|c| c.system.contains("conflicting_non_send")
                && c.code == "error[B0002]")
    );
}

#[test]
fn deterministic_report_order() {
    let build = || {
        let mut app = App::new();
        app.init_resource::<Counter>().add_systems(
            Update,
            (
                conflicting_resources,
                conflicting_queries,
                conflicting_component_mut_pair,
            ),
        );
        scan_world(app.world_mut()).format_report()
    };
    let first = build();
    for _ in 0..8 {
        assert_eq!(first, build());
    }
}

#[test]
fn scan_world_can_be_used_without_plugin() {
    let mut world = World::new();
    world.init_resource::<Counter>();
    let mut schedule = Schedule::new(Update);
    schedule.add_systems(conflicting_resources);
    world.add_schedule(schedule);

    let report = scan_world(&mut world);
    assert_eq!(report.conflicts.len(), 1);
    let conflict = &report.conflicts[0];
    assert_eq!(conflict.code, "error[B0002]");
    assert_eq!(conflict.schedule, "Update");
    assert!(conflict.system.contains("conflicting_resources"));
    assert!(conflict.location.is_some());
}

// ---------------------------------------------------------------------------
// P0: assert helper, finish() scan, dedup/invalidations, other-panic split
// ---------------------------------------------------------------------------

#[test]
fn assert_helper_scans_and_fails_without_plugin() {
    // Clean app: helper passes, stores report, app still runs afterwards.
    let mut app = App::new();
    app.init_resource::<Counter>()
        .add_systems(Update, ok_system);
    assert_no_param_conflicts(&mut app);
    assert!(app.world().resource::<ParamConflictReport>().is_clean());
    app.update();
    assert_eq!(app.world().resource::<Counter>().0, 1);

    // Conflicting app: helper panics with the formatted report.
    let mut app = App::new();
    app.init_resource::<Counter>()
        .add_systems(Update, (ok_system, conflicting_resources));
    let result = catch_unwind(AssertUnwindSafe(|| assert_no_param_conflicts(&mut app)));
    let payload = result.expect_err("assert helper should panic on conflicts");
    let message = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("");
    assert!(message.contains("conflicting_resources"), "{message}");
    assert!(message.contains("error[B0002]"), "{message}");

    let report = app.world().resource::<ParamConflictReport>();
    assert_eq!(report.conflicts.len(), 1, "{report:#?}");
    assert_eq!(app.world().resource::<Counter>().0, 0);
}

#[test]
fn finish_scan_covers_main_schedule() {
    let mut app = App::new();
    app.add_plugins(ParamConflictPlugin::default())
        .init_resource::<Counter>()
        .add_systems(Main, conflicting_resources);

    let result = catch_unwind(AssertUnwindSafe(|| app.finish()));
    let payload = result.expect_err("finish scan should panic on conflicts");
    let message = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("");
    assert!(message.contains("`Main`"), "{message}");
    assert!(message.contains("conflicting_resources"), "{message}");

    let report = app.world().resource::<ParamConflictReport>();
    assert_eq!(report.conflicts.len(), 1, "{report:#?}");
    assert_eq!(report.conflicts[0].schedule, "Main");
    assert!(report.conflicts[0].system.contains("conflicting_resources"));
}

#[test]
fn app_run_flow_reports_conflicts_from_finish_scan() {
    let mut app = App::new();
    app.add_plugins(ParamConflictPlugin::default())
        .init_resource::<Counter>()
        .add_systems(Update, (ok_system, conflicting_resources));

    let result = catch_unwind(AssertUnwindSafe(|| {
        let _ = app.run();
    }));
    let payload = result.expect_err("App::run flow should fail on conflicts");
    let message = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("");
    assert!(message.contains("conflicting_resources"), "{message}");
    assert!(message.contains("error[B0002]"), "{message}");
}

#[test]
fn finish_scan_is_not_repeated_at_startup() {
    let mut app = App::new();
    app.add_plugins(ParamConflictPlugin::default())
        .init_resource::<Counter>()
        .add_systems(Update, ok_system);

    app.finish();
    assert!(
        app.world()
            .resource::<ParamConflictReport>()
            .scanned_schedules
            .iter()
            .any(|s| s == "Main"),
        "finish() should scan Main"
    );

    // The startup scan should be skipped (same schedule fingerprint), so the
    // report from finish() (including "Main") remains untouched.
    app.update();
    assert_eq!(app.world().resource::<Counter>().0, 1);
    let report = app.world().resource::<ParamConflictReport>();
    assert!(report.is_clean(), "{report:#?}");
    assert!(
        report.scanned_schedules.iter().any(|s| s == "Main"),
        "startup scan should have been skipped: {report:#?}"
    );
}

#[test]
fn systems_added_after_finish_are_scanned_at_startup() {
    let mut app = App::new();
    app.add_plugins(ParamConflictPlugin::default())
        .init_resource::<Counter>()
        .add_systems(Update, ok_system);

    app.finish();
    // Add a conflicting system after finish(); the fingerprint changes, so the
    // startup scan must run and catch it before Update executes.
    app.add_systems(Update, conflicting_resources);

    let result = catch_unwind(AssertUnwindSafe(|| app.update()));
    assert!(result.is_err(), "startup scan should catch the added conflict");
    let report = app.world().resource::<ParamConflictReport>();
    assert_eq!(report.conflicts.len(), 1, "{report:#?}");
    assert!(report.conflicts[0].system.contains("conflicting_resources"));
    assert_eq!(app.world().resource::<Counter>().0, 0);
}

struct PanickingParam;

// SAFETY: This test-only param never accesses the world and returns itself.
unsafe impl SystemParam for PanickingParam {
    type State = ();
    type Item<'world, 'state> = PanickingParam;

    fn init_state(_world: &mut World) -> Self::State {}

    fn init_access(
        _state: &Self::State,
        _system_meta: &mut SystemMeta,
        _component_access_set: &mut FilteredAccessSet,
        _world: &mut World,
    ) {
        panic!("custom parameter initialization exploded");
    }

    unsafe fn get_param<'world, 'state>(
        _state: &'state mut Self::State,
        _system_meta: &SystemMeta,
        _world: UnsafeWorldCell<'world>,
        _change_tick: Tick,
    ) -> Result<Self::Item<'world, 'state>, SystemParamValidationError> {
        Ok(PanickingParam)
    }
}

fn other_panic_system(_param: PanickingParam) {}

struct ExtractLikeParam;

// SAFETY: this test param never returns a value; it only exercises the panic
// message raised by Bevy's `Extract<...>` params outside extraction.
unsafe impl SystemParam for ExtractLikeParam {
    type State = ();
    type Item<'w, 's> = ExtractLikeParam;

    fn init_state(_world: &mut World) -> Self::State {}

    fn init_access(
        _state: &Self::State,
        _system_meta: &mut SystemMeta,
        _component_access_set: &mut FilteredAccessSet,
        _world: &mut World,
    ) {
        panic!("Requested resource bevy_render::MainWorld does not exist in the `World`.");
    }

    unsafe fn get_param<'world, 'state>(
        _state: &'state mut Self::State,
        _system_meta: &SystemMeta,
        _world: UnsafeWorldCell<'world>,
        _change_tick: Tick,
    ) -> Result<Self::Item<'world, 'state>, SystemParamValidationError> {
        Ok(ExtractLikeParam)
    }
}

fn extract_like_system(_param: ExtractLikeParam) {}

#[test]
fn extract_mainworld_panic_is_not_reported_as_init_panic() {
    let mut app = App::new();
    app.add_systems(Update, extract_like_system);
    let report = scan_app(&mut app);
    assert!(report.is_clean(), "{report:#?}");
    assert!(
        report.other_init_panics.is_empty(),
        "Extract<...> MainWorld panic should be ignored: {report:#?}"
    );
}

#[test]
fn other_init_panics_are_separate_from_param_conflicts() {
    let mut app = App::new();
    app.add_systems(Update, other_panic_system);

    let report = scan_app(&mut app);
    assert!(report.is_clean(), "{report:#?}");
    assert_eq!(report.other_init_panics.len(), 1, "{report:#?}");
    assert!(
        report.other_init_panics[0]
            .message
            .contains("custom parameter initialization exploded")
    );
    assert!(report.other_init_panics[0].location.is_some());

    // The assert helper only fails on B0001/B0002, so this must not panic.
    let mut app = App::new();
    app.add_systems(Update, other_panic_system);
    let result = catch_unwind(AssertUnwindSafe(|| assert_no_param_conflicts(&mut app)));
    assert!(result.is_ok(), "other init panics must not fail the assert helper");
    let report = app.world().resource::<ParamConflictReport>();
    assert!(report.is_clean());
    assert_eq!(report.other_init_panics.len(), 1);
}

// ---------------------------------------------------------------------------
// P1: scope/config, JSON, sub-apps, nested params, states, fallback hook
// ---------------------------------------------------------------------------

#[test]
fn scan_scope_filters_schedules_and_systems() {
    let mut app = App::new();
    app.init_resource::<Counter>()
        .add_systems(Update, (conflicting_resources, conflicting_queries))
        .add_systems(Startup, conflicting_component_mut_pair);

    let exclude_scope = ScanScope {
        exclude_schedules: vec!["Startup".into()],
        exclude_systems: vec!["conflicting_queries".into()],
        ..ScanScope::default()
    };
    let report = scan_world_with_scope(app.world_mut(), &exclude_scope);
    assert_eq!(report.conflicts.len(), 1, "{report:#?}");
    assert!(report.conflicts[0].system.contains("conflicting_resources"));
    assert!(!report.scanned_schedules.iter().any(|s| s == "Startup"));

    let include_scope = ScanScope {
        include_schedules: Some(vec!["Startup".into()]),
        include_systems: Some(vec!["conflicting_component_mut_pair".into()]),
        ..ScanScope::default()
    };
    let report = scan_world_with_scope(app.world_mut(), &include_scope);
    assert_eq!(report.conflicts.len(), 1, "{report:#?}");
    assert_eq!(report.conflicts[0].schedule, "Startup");
    assert_eq!(report.scanned_schedules, vec!["Startup".to_string()]);

    // Plugin scope is stored in ScanConfig and used by scan_app.
    let mut app = App::new();
    app.add_plugins(ParamConflictPlugin {
        scope: ScanScope {
            exclude_systems: vec!["conflicting_resources".into()],
            ..ScanScope::default()
        },
        ..ParamConflictPlugin::default()
    })
    .init_resource::<Counter>()
    .add_systems(Update, conflicting_resources);
    let report = scan_app(&mut app);
    assert!(report.is_clean(), "{report:#?}");
}

#[test]
fn json_report_is_valid_and_escaped() {
    let mut app = App::new();
    app.init_resource::<Counter>()
        .add_systems(Update, conflicting_resources);
    let report = scan_world(app.world_mut());
    let value: serde_json::Value = serde_json::from_str(&report.to_json()).unwrap();
    assert_eq!(value["app"], "<world>");
    assert_eq!(value["conflicts"][0]["code"], "error[B0002]");
    assert!(
        value["conflicts"][0]["system"]
            .as_str()
            .unwrap()
            .contains("conflicting_resources")
    );
    assert_eq!(value["other_init_panics"], serde_json::json!([]));

    let mut synthetic = ParamConflictReport {
        app: "App\"Quote".into(),
        ..ParamConflictReport::default()
    };
    synthetic.conflicts.push(ParamConflict {
        schedule: "Update".into(),
        system: "s".into(),
        target: ConflictTarget::System,
        code: "error[B0001]",
        message: "line1\n\"quoted\"\\slash\ttab".into(),
        location: Some("a/b.rs:1:2".into()),
    });
    let value: serde_json::Value = serde_json::from_str(&synthetic.to_json()).unwrap();
    assert_eq!(value["app"], "App\"Quote");
    assert_eq!(
        value["conflicts"][0]["message"],
        "line1\n\"quoted\"\\slash\ttab"
    );

    // Plugin JSON format emits parseable JSON in its panic message.
    let mut app = App::new();
    app.add_plugins(ParamConflictPlugin {
        format: ReportFormat::Json,
        ..ParamConflictPlugin::default()
    })
    .init_resource::<Counter>()
    .add_systems(Update, conflicting_resources);
    let result = catch_unwind(AssertUnwindSafe(|| app.finish()));
    let payload = result.expect_err("JSON plugin should fail on conflicts");
    let message = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("");
    let value: serde_json::Value = serde_json::from_str(message).unwrap();
    assert_eq!(value["app"], "Main");
    assert_eq!(value["conflicts"][0]["code"], "error[B0002]");
}

#[derive(AppLabel, Clone, Debug, Hash, PartialEq, Eq)]
struct RenderApp;

#[test]
fn sub_app_conflicts_are_scanned_and_labeled() {
    let mut app = App::new();
    app.add_plugins(ParamConflictPlugin::default())
        .init_resource::<Counter>();

    let mut sub = SubApp::new();
    sub.add_systems(Update, conflicting_resources);
    sub.update_schedule = Some(Update.intern());
    app.sub_apps_mut()
        .sub_apps
        .insert(RenderApp.intern(), sub);

    let result = catch_unwind(AssertUnwindSafe(|| app.finish()));
    let payload = result.expect_err("finish should scan sub-apps");
    let message = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("");
    assert!(message.contains("RenderApp"), "{message}");
    assert!(message.contains("conflicting_resources"), "{message}");

    let sub = app
        .sub_apps()
        .sub_apps
        .get(&RenderApp.intern())
        .expect("RenderApp sub-app exists");
    let report = sub.world().resource::<ParamConflictReport>();
    assert_eq!(report.app, "RenderApp");
    assert_eq!(report.conflicts.len(), 1, "{report:#?}");

    // assert helper scans sub-apps as well.
    let mut app = App::new();
    let mut sub = SubApp::new();
    sub.add_systems(Update, conflicting_resources);
    sub.update_schedule = Some(Update.intern());
    app.sub_apps_mut()
        .sub_apps
        .insert(RenderApp.intern(), sub);

    let result = catch_unwind(AssertUnwindSafe(|| assert_no_param_conflicts(&mut app)));
    let payload = result.expect_err("helper should scan sub-apps");
    let message = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("");
    assert!(message.contains("RenderApp"), "{message}");
    assert!(message.contains("conflicting_resources"), "{message}");

    let reports = scan_all_apps(&mut app);
    assert!(reports.iter().any(|r| r.app == "Main" && r.is_clean()));
    assert!(
        reports
            .iter()
            .any(|r| r.app == "RenderApp" && !r.is_clean())
    );
}

#[derive(SystemParam)]
#[allow(dead_code)]
struct ConflictingNested<'w, 's> {
    write: Query<'w, 's, &'static mut A>,
    read: Query<'w, 's, &'static A>,
}

fn nested_param_system(_param: ConflictingNested) {}

#[test]
fn nested_derived_system_param_conflict_is_detected() {
    let mut app = App::new();
    app.add_plugins(ParamConflictPlugin::default())
        .add_systems(Update, nested_param_system);

    let result = catch_unwind(AssertUnwindSafe(|| app.update()));
    assert!(result.is_err(), "nested param conflict should fail");
    let report = app.world().resource::<ParamConflictReport>();
    assert_eq!(report.conflicts.len(), 1, "{report:#?}");
    assert_eq!(report.conflicts[0].code, "error[B0001]");
    assert!(report.conflicts[0].system.contains("nested_param_system"));
}

#[derive(States, Default, Debug, Clone, PartialEq, Eq, Hash)]
#[allow(dead_code)]
enum GameState {
    #[default]
    Menu,
    Playing,
}

#[test]
fn state_on_enter_schedule_conflicts_are_scanned() {
    let mut app = App::new();
    // Put StatesPlugin before our plugin to verify that the scan schedule is
    // still inserted before StateTransition.
    app.add_plugins((StatesPlugin, ParamConflictPlugin::default()))
        .init_state::<GameState>()
        .init_resource::<Counter>()
        .add_systems(OnEnter(GameState::Menu), conflicting_resources);

    let result = catch_unwind(AssertUnwindSafe(|| app.finish()));
    let payload = result.expect_err("finish scan should catch OnEnter conflict");
    let message = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("");
    assert!(message.contains("conflicting_resources"), "{message}");

    let report = app.world().resource::<ParamConflictReport>();
    assert_eq!(report.conflicts.len(), 1, "{report:#?}");
    assert!(
        report.conflicts[0].schedule.contains("OnEnter"),
        "{:?}",
        report.conflicts[0].schedule
    );
}

#[test]
fn fallback_hook_records_run_system_and_system_state_conflicts() {
    let _guard = FALLBACK_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    clear_uncaught_param_conflicts();

    // run_system path: not part of any schedule.
    let mut world = World::new();
    world.init_resource::<Counter>();
    let id = world.register_system(conflicting_resources);
    let result = catch_unwind(AssertUnwindSafe(|| {
        let _ = world.run_system(id);
    }));
    assert!(result.is_err());
    let list = take_uncaught_param_conflicts();
    assert!(
        list.iter().any(|u| u.code == "error[B0002]"
            && u.message.contains("conflicting_resources")
            && u.location.is_some()),
        "{list:#?}"
    );

    // SystemState::new path.
    let mut world = World::new();
    let result = catch_unwind(AssertUnwindSafe(|| {
        let _state: SystemState<(
            Query<'static, 'static, &'static mut A>,
            Query<'static, 'static, &'static A>,
        )> = SystemState::new(&mut world);
    }));
    assert!(result.is_err());
    let list = take_uncaught_param_conflicts();
    assert!(
        list.iter()
            .any(|u| u.code == "error[B0001]" && u.location.is_some()),
        "{list:#?}"
    );
}

#[test]
fn fallback_hook_records_observer_conflict() {
    let _guard = FALLBACK_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    clear_uncaught_param_conflicts();

    let mut world = World::new();
    let result = catch_unwind(AssertUnwindSafe(|| {
        world.add_observer(
            |_trigger: On<Add, A>, _write: Query<&mut A>, _read: Query<&A>| {},
        );
        world.flush();
    }));
    let list = take_uncaught_param_conflicts();
    assert!(
        result.is_err() || !list.is_empty(),
        "observer conflict should panic and/or be recorded"
    );
    assert!(
        list.iter().any(|u| u.code == "error[B0001]"),
        "{list:#?}"
    );
}

#[test]
fn system_names_enabled_in_test_build() {
    assert!(system_names_enabled());
}

#[test]
fn version_metadata_matches_bevy_019_archive_line() {
    assert_eq!(PROBE_VERSION, "0.2.0");
    assert_eq!(SUPPORTED_BEVY_MINOR, "0.19");
}

#[test]
fn minimal_plugins_smoke_with_real_bevy_plugin_set() {
    // Realistic plugin set (MinimalPlugins = TaskPool + FrameCount + Time +
    // ScheduleRunner, plus LogPlugin via Features and StatesPlugin) to check
    // for false positives / initialization side effects on Bevy's own systems.
    let mut app = bevy::prelude::App::new();
    app.add_plugins((
        bevy::MinimalPlugins,
        bevy::log::LogPlugin::default(),
        StatesPlugin,
        ParamConflictPlugin {
            log_reports: true,
            ..ParamConflictPlugin::default()
        },
    ))
    .init_state::<GameState>()
    .init_resource::<Counter>()
    .add_systems(Update, ok_system)
    .add_systems(Startup, ok_system)
    .add_systems(OnEnter(GameState::Menu), ok_system);

    app.finish();
    app.cleanup();
    app.update();

    let report = app.world().resource::<ParamConflictReport>();
    assert!(report.is_clean(), "{report:#?}");
    assert!(
        report.other_init_panics.is_empty(),
        "unexpected init panics from real plugins: {report:#?}"
    );
    // Startup + OnEnter(Menu) + Update + maybe First frame.
    assert!(app.world().resource::<Counter>().0 >= 3);
    assert!(report.scanned_schedules.iter().any(|s| s == "Update"));
    assert!(report.scanned_schedules.iter().any(|s| s.contains("OnEnter")));
}
