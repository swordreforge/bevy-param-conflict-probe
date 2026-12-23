//! Test-time detection of Bevy system parameter conflicts (B0001 / B0002).
//!
//! Bevy reports these conflicts by panicking while a schedule initializes its
//! systems. This crate scans registered schedules and initializes each system
//! (and its run conditions) individually inside `catch_unwind`, collecting all
//! parameter conflicts into a [`ParamConflictReport`].
//!
//! Main entry points:
//!
//! - [`ParamConflictPlugin`]: scans in `Plugin::finish` (all app worlds) and in
//!   a schedule placed before every startup schedule (main world). Fails fast
//!   on B0001/B0002.
//! - [`assert_no_param_conflicts`]: explicit test assertion over all app worlds.
//! - [`scan_world`] / [`scan_world_with_scope`] / [`scan_app`] /
//!   [`scan_all_apps`]: non-panicking report collection.
//! - A panic-hook fallback records B0001/B0002 panics that happen outside
//!   scanned schedules (observers, `run_system`, `SystemState::new`, ...).
//!
//! # Version compatibility
//!
//! This crate line (`0.3.x`) targets **Bevy 0.20.x** (minimum `0.20.0`).
//! Other crate lines: `0.1.x` targets Bevy `0.18.x`; `0.2.x` targets Bevy
//! `0.19.x`. One crate version only supports one Bevy minor series; see
//! `README.md` and `docs/versioning.md`.

/// Crate version of this detection plugin (`0.3.x` for the Bevy 0.20.x line).
pub const PROBE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Bevy minor series supported by this crate line.
pub const SUPPORTED_BEVY_MINOR: &str = "0.20";

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, Once};

use bevy_app::{App, MainScheduleOrder, Plugin, SubApp};
use bevy_ecs::schedule::{Schedule, ScheduleLabel, Schedules};
use bevy_ecs::system::System;
use bevy_ecs::world::World;

/// Schedule inserted at the very beginning of the startup phase (index 0). It
/// only contains the conflict scanner, so it is always safe to initialize.
#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ParamConflictScan;

/// What kind of ECS item contained the conflicting parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConflictTarget {
    /// Parameters of a system.
    System,
    /// Parameters of a `run_if` condition attached to a system.
    SystemCondition,
    /// Parameters of a `run_if` condition attached to a system set.
    SetCondition,
}

impl ConflictTarget {
    fn label(self) -> &'static str {
        match self {
            ConflictTarget::System => "system",
            ConflictTarget::SystemCondition => "system run condition",
            ConflictTarget::SetCondition => "set run condition",
        }
    }
}

/// A Bevy system parameter conflict (`error[B0001]` or `error[B0002]`).
#[derive(Debug, Clone)]
pub struct ParamConflict {
    pub schedule: String,
    pub system: String,
    pub target: ConflictTarget,
    /// Always `"error[B0001]"` or `"error[B0002]"`.
    pub code: &'static str,
    pub message: String,
    pub location: Option<String>,
}

/// An initialization panic that is not a B0001/B0002 parameter conflict.
///
/// These are kept separate because the scanner initializes schedules earlier
/// than Bevy normally would. They are diagnostics and never hard failures.
#[derive(Debug, Clone)]
pub struct OtherInitPanic {
    pub schedule: String,
    pub system: String,
    pub target: ConflictTarget,
    pub message: String,
    pub location: Option<String>,
}

/// A B0001/B0002 panic observed by the panic-hook fallback outside of a scan
/// (observer registration, `run_system`, `SystemState::new`, ...).
#[derive(Debug, Clone)]
pub struct UncaughtParamConflict {
    pub code: &'static str,
    pub message: String,
    pub location: Option<String>,
    pub thread: String,
}

/// Output format used when the plugin prints a report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReportFormat {
    #[default]
    Text,
    Json,
}

/// Scope filter for schedules and systems.
///
/// - schedule names are matched exactly against labels' `Debug` output
///   (e.g. `"Update"`, `"Startup"`, `"Main"`)
/// - system/condition names are matched by substring against their full names
///   (e.g. `"my_game::"` or `"conflicting_resources"`)
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct ScanScope {
    /// If `Some`, only these schedules are scanned.
    pub include_schedules: Option<Vec<String>>,
    /// Schedules that are always skipped.
    pub exclude_schedules: Vec<String>,
    /// If `Some`, only systems/conditions whose name contains one of these
    /// substrings are scanned.
    pub include_systems: Option<Vec<String>>,
    /// Systems/conditions whose name contains one of these substrings are
    /// skipped.
    pub exclude_systems: Vec<String>,
}

impl ScanScope {
    /// Scan everything.
    pub fn all() -> Self {
        Self::default()
    }

    pub fn allows_schedule(&self, name: &str) -> bool {
        if self.exclude_schedules.iter().any(|s| s == name) {
            return false;
        }
        match &self.include_schedules {
            Some(list) => list.iter().any(|s| s == name),
            None => true,
        }
    }

    pub fn allows_system(&self, name: &str) -> bool {
        if self.exclude_systems.iter().any(|p| name.contains(p)) {
            return false;
        }
        match &self.include_systems {
            Some(list) => list.iter().any(|p| name.contains(p)),
            None => true,
        }
    }
}

/// Resource installed by the plugin, and also returned by scanning functions.
#[derive(Debug, Clone, Default, bevy_ecs::resource::Resource)]
pub struct ParamConflictReport {
    /// `"Main"` or the sub-app label (e.g. `"RenderApp"`), or `"<world>"`.
    pub app: String,
    /// B0001/B0002 parameter conflicts. Hard failures.
    pub conflicts: Vec<ParamConflict>,
    /// Other panics caught during initialization. Diagnostics only.
    pub other_init_panics: Vec<OtherInitPanic>,
    pub scanned_schedules: Vec<String>,
    /// Non-fatal warnings, e.g. Bevy's `debug` feature being disabled.
    pub warnings: Vec<String>,
}

impl ParamConflictReport {
    /// True when there are no B0001/B0002 parameter conflicts.
    pub fn is_clean(&self) -> bool {
        self.conflicts.is_empty()
    }

    pub fn has_other_init_panics(&self) -> bool {
        !self.other_init_panics.is_empty()
    }

    pub fn param_conflicts(&self) -> impl Iterator<Item = &ParamConflict> {
        self.conflicts.iter()
    }

    /// Human readable multi-line report (text format, including other init panics).
    pub fn format_report(&self) -> String {
        self.format_with(ReportFormat::Text, true)
    }

    /// Report in the requested format.
    pub fn format_with(&self, format: ReportFormat, include_other_panics: bool) -> String {
        match format {
            ReportFormat::Text => self.format_text(include_other_panics),
            ReportFormat::Json => self.to_json_with_other(include_other_panics),
        }
    }

    /// JSON representation (all fields, including other init panics).
    pub fn to_json(&self) -> String {
        self.to_json_with_other(true)
    }

    fn format_text(&self, include_other: bool) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "system parameter conflict scan [app `{}`]: {} param conflict(s) (B0001/B0002) across {} schedule(s)",
            self.app,
            self.conflicts.len(),
            self.scanned_schedules.len(),
        );
        for w in &self.warnings {
            let _ = writeln!(out, "  warning: {w}");
        }
        for c in &self.conflicts {
            let _ = writeln!(
                out,
                "  [{}] schedule `{}` / {} `{}`",
                c.code,
                c.schedule,
                c.target.label(),
                c.system
            );
            let _ = writeln!(out, "      {}", c.message);
            if let Some(loc) = &c.location {
                let _ = writeln!(out, "      at {loc}");
            }
        }
        if include_other && !self.other_init_panics.is_empty() {
            let _ = writeln!(
                out,
                "other initialization panics (not param conflicts; may be order-dependent): {}",
                self.other_init_panics.len()
            );
            for p in &self.other_init_panics {
                let _ = writeln!(
                    out,
                    "  [init panic] schedule `{}` / {} `{}`",
                    p.schedule,
                    p.target.label(),
                    p.system
                );
                let _ = writeln!(out, "      {}", p.message);
                if let Some(loc) = &p.location {
                    let _ = writeln!(out, "      at {loc}");
                }
            }
        }
        out
    }

    fn to_json_with_other(&self, include_other: bool) -> String {
        let mut out = String::from("{");
        let _ = write!(out, "\"app\":{},", json_string(&self.app));

        let _ = write!(out, "\"conflicts\":[");
        for (i, c) in self.conflicts.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"schedule\":{},\"system\":{},\"target\":{},\"code\":{},\"message\":{},\"location\":{}}}",
                json_string(&c.schedule),
                json_string(&c.system),
                json_string(c.target.label()),
                json_string(c.code),
                json_string(&c.message),
                json_opt_string(&c.location),
            );
        }
        out.push_str("],\"other_init_panics\":[");
        if include_other {
            for (i, p) in self.other_init_panics.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let _ = write!(
                    out,
                    "{{\"schedule\":{},\"system\":{},\"target\":{},\"message\":{},\"location\":{}}}",
                    json_string(&p.schedule),
                    json_string(&p.system),
                    json_string(p.target.label()),
                    json_string(&p.message),
                    json_opt_string(&p.location),
                );
            }
        }
        out.push_str("],\"scanned_schedules\":[");
        for (i, s) in self.scanned_schedules.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&json_string(s));
        }
        out.push_str("],\"warnings\":[");
        for (i, w) in self.warnings.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&json_string(w));
        }
        out.push_str("]}");
        out
    }
}

fn json_opt_string(value: &Option<String>) -> String {
    match value {
        Some(s) => json_string(s),
        None => "null".to_string(),
    }
}

fn json_string(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 2);
    out.push('"');
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Plugin that scans all registered schedules before the app runs.
///
/// - In `Plugin::finish`, all app worlds (main + sub-apps) are scanned,
///   including `Main`.
/// - If the app is driven with `App::update()` without `finish()`, a dedicated
///   schedule inserted at startup index 0 scans the main world before any
///   startup schedule runs.
/// - Duplicate scans are skipped while the schedule structure is unchanged.
///
/// The plugin always panics on B0001/B0002 conflicts. For non-panicking report
/// collection use [`scan_world`] / [`scan_app`] / [`scan_all_apps`].
#[derive(Debug, Clone)]
pub struct ParamConflictPlugin {
    /// Print non-B0001/B0002 initialization panics as a separate informational
    /// section. They never cause a hard failure. Default true.
    pub report_other_init_panics: bool,
    /// Schedule/system scope filter. Default scans everything.
    pub scope: ScanScope,
    /// Text or JSON output for plugin emissions. Default text.
    pub format: ReportFormat,
    /// Also send reports through the `log` crate (`error!` for conflicts,
    /// `warn!` for other init panics). With the `tracing` feature enabled they
    /// are also sent through `tracing` events. Default false.
    pub log_reports: bool,
}

impl Default for ParamConflictPlugin {
    fn default() -> Self {
        Self {
            report_other_init_panics: true,
            scope: ScanScope::default(),
            format: ReportFormat::Text,
            log_reports: false,
        }
    }
}

impl Plugin for ParamConflictPlugin {
    fn build(&self, app: &mut App) {
        install_panic_capture_hook();
        if !system_names_enabled() {
            eprintln!(
                "[param-conflict-probe] warning: Bevy's `debug` feature is disabled; \
                 system names will be placeholders. Enable the `debug` feature on \
                 `bevy_ecs` (or `bevy`) for readable reports."
            );
        }
        app.init_resource::<ParamConflictReport>();
        app.init_resource::<ScanState>();
        app.insert_resource(ScanConfig {
            report_other_init_panics: self.report_other_init_panics,
            scope: self.scope.clone(),
            format: self.format,
            log_reports: self.log_reports,
        });
        app.add_schedule(Schedule::new(ParamConflictScan));
        app.add_systems(ParamConflictScan, scan_system);

        // Make the scan schedule the very first thing executed in the startup
        // phase (before StateTransition, PreStartup, ...).
        if let Some(mut order) = app.world_mut().get_resource_mut::<MainScheduleOrder>() {
            let already_present = order
                .startup_labels
                .iter()
                .any(|l| (**l).eq(&ParamConflictScan));
            if !already_present {
                order.startup_labels.insert(0, ParamConflictScan.intern());
            }
        }
    }

    fn finish(&self, app: &mut App) {
        let config = ScanConfig {
            report_other_init_panics: self.report_other_init_panics,
            scope: self.scope.clone(),
            format: self.format,
            log_reports: self.log_reports,
        };
        let results = scan_all_app_worlds(app, &config.scope);

        let mut visible_messages = Vec::new();
        let mut conflict_messages = Vec::new();
        for (report, fresh) in results {
            if !report.is_clean() {
                let msg = report.format_with(config.format, config.report_other_init_panics);
                conflict_messages.push(msg.clone());
                visible_messages.push(msg);
            } else if fresh
                && config.report_other_init_panics
                && report.has_other_init_panics()
            {
                visible_messages
                    .push(report.format_with(config.format, config.report_other_init_panics));
            }
        }

        if !visible_messages.is_empty() {
            let message = visible_messages.join("\n");
            eprintln!("{message}");
            if config.log_reports {
                emit_log(&message, !conflict_messages.is_empty());
            }
        }
        if !conflict_messages.is_empty() {
            suppress_fallback_and_panic(conflict_messages.join("\n"));
        }
    }
}

#[derive(bevy_ecs::resource::Resource, Clone)]
struct ScanConfig {
    report_other_init_panics: bool,
    scope: ScanScope,
    format: ReportFormat,
    log_reports: bool,
}

impl Default for ScanConfig {
    fn default() -> Self {
        Self {
            report_other_init_panics: true,
            scope: ScanScope::default(),
            format: ReportFormat::Text,
            log_reports: false,
        }
    }
}

/// Tracks which schedule structure was last scanned so that `finish`, the
/// startup scan, and explicit helper calls do not scan twice.
#[derive(bevy_ecs::resource::Resource, Default)]
struct ScanState {
    last_fingerprint: Option<u64>,
}

/// Exclusive system stored in the `ParamConflictScan` schedule.
fn scan_system(world: &mut World) {
    let config = world.resource::<ScanConfig>().clone();
    let (report, fresh) = ensure_scan_with(world, "Main", &config.scope);
    if fresh {
        emit_single(&report, &config);
    }
}

fn emit_single(report: &ParamConflictReport, config: &ScanConfig) {
    let visible = !report.is_clean()
        || (config.report_other_init_panics && report.has_other_init_panics());
    if !visible {
        return;
    }
    let message = report.format_with(config.format, config.report_other_init_panics);
    eprintln!("{message}");
    if config.log_reports {
        emit_log(&message, !report.is_clean());
    }
    if !report.is_clean() {
        suppress_fallback_and_panic(message);
    }
}

fn emit_log(message: &str, conflicts_present: bool) {
    if conflicts_present {
        log::error!(target: "bevy_param_conflict_probe", "{message}");
    } else {
        log::warn!(target: "bevy_param_conflict_probe", "{message}");
    }
    #[cfg(feature = "tracing")]
    {
        if conflicts_present {
            tracing::error!(target: "bevy_param_conflict_probe", "{message}");
        } else {
            tracing::warn!(target: "bevy_param_conflict_probe", "{message}");
        }
    }
}

/// Returns true when Bevy's `debug` feature is enabled (system names readable).
pub fn system_names_enabled() -> bool {
    !bevy_utils::prelude::DebugName::type_name::<u8>()
        .to_string()
        .contains("Enable the debug feature")
}

// ---------------------------------------------------------------------------
// Public scanning API
// ---------------------------------------------------------------------------

/// Force-scan every schedule in `world` with the default scope. Does not panic
/// and does not use the plugin's scan cache.
pub fn scan_world(world: &mut World) -> ParamConflictReport {
    scan_world_with_scope(world, &ScanScope::default())
}

/// Force-scan `world` with a custom [`ScanScope`]. The report's `app` field is
/// set to `"<world>"`.
pub fn scan_world_with_scope(world: &mut World, scope: &ScanScope) -> ParamConflictReport {
    install_panic_capture_hook();
    let mut report = scan_world_inner(world, scope);
    report.app = "<world>".to_string();
    report
}

/// Scan the main world of `app` (using the plugin's scope if installed),
/// store the report in `ParamConflictReport`, and return it. Does not panic on
/// conflicts. Reuses a cached report if the schedule structure is unchanged.
pub fn scan_app(app: &mut App) -> ParamConflictReport {
    let scope = app
        .world()
        .get_resource::<ScanConfig>()
        .map(|c| c.scope.clone())
        .unwrap_or_default();
    ensure_scan_with(app.world_mut(), "Main", &scope).0
}

/// Scan the main world and all sub-app worlds of `app` without panicking.
pub fn scan_all_apps(app: &mut App) -> Vec<ParamConflictReport> {
    let scope = app
        .world()
        .get_resource::<ScanConfig>()
        .map(|c| c.scope.clone())
        .unwrap_or_default();
    scan_all_app_worlds(app, &scope)
        .into_iter()
        .map(|(report, _fresh)| report)
        .collect()
}

/// Test assertion helper: scan all app worlds (or reuse cached scans), print
/// findings, and panic if any B0001/B0002 conflict exists in any world.
///
/// Other initialization panics and warnings are printed as diagnostics but do
/// not fail. The panic happens outside any system, so it bypasses Bevy's
/// `FallbackErrorHandler`.
pub fn assert_no_param_conflicts(app: &mut App) {
    let config = app
        .world()
        .get_resource::<ScanConfig>()
        .cloned()
        .unwrap_or_default();
    let results = scan_all_app_worlds(app, &config.scope);

    let mut failures = Vec::new();
    let mut diagnostics = Vec::new();
    for (report, _fresh) in &results {
        let has_warnings = !report.warnings.is_empty();
        if !report.is_clean() {
            failures.push(report.format_report());
        } else if (config.report_other_init_panics && report.has_other_init_panics())
            || has_warnings
        {
            diagnostics.push(report.format_report());
        }
    }

    if !diagnostics.is_empty() {
        eprintln!("{}", diagnostics.join("\n"));
    }
    if !failures.is_empty() {
        let message = failures.join("\n");
        eprintln!("{message}");
        suppress_fallback_and_panic(message);
    }
}

fn ensure_scan_with(
    world: &mut World,
    app_label: &str,
    scope: &ScanScope,
) -> (ParamConflictReport, bool) {
    let fingerprint = schedule_fingerprint(world, scope);
    if let Some(state) = world.get_resource::<ScanState>() {
        if state.last_fingerprint == Some(fingerprint) {
            if let Some(report) = world.get_resource::<ParamConflictReport>() {
                let mut report = report.clone();
                report.app = app_label.to_string();
                return (report, false);
            }
        }
    }

    let mut report = scan_world_inner(world, scope);
    report.app = app_label.to_string();
    world.insert_resource(report.clone());
    if let Some(mut state) = world.get_resource_mut::<ScanState>() {
        state.last_fingerprint = Some(fingerprint);
    } else {
        world.insert_resource(ScanState {
            last_fingerprint: Some(fingerprint),
        });
    }
    (report, true)
}

fn scan_all_app_worlds(
    app: &mut App,
    scope: &ScanScope,
) -> Vec<(ParamConflictReport, bool)> {
    let mut results = Vec::new();
    let sub_apps = app.sub_apps_mut();
    results.push(ensure_scan_with(sub_apps.main.world_mut(), "Main", scope));

    let mut others: Vec<(String, &mut SubApp)> = sub_apps
        .sub_apps
        .iter_mut()
        .map(|(label, sub_app)| (format!("{label:?}"), sub_app))
        .collect();
    others.sort_by(|a, b| a.0.cmp(&b.0));
    for (label, sub_app) in others {
        results.push(ensure_scan_with(sub_app.world_mut(), &label, scope));
    }
    results
}

/// Fingerprint of the schedule structure relevant to parameter conflicts:
/// schedule labels, system names, system run-condition names, set
/// run-condition names, and the scope filter.
fn schedule_fingerprint(world: &World, scope: &ScanScope) -> u64 {
    let mut entries: Vec<String> = Vec::new();
    if let Some(schedules) = world.get_resource::<Schedules>() {
        for (label, schedule) in schedules.iter() {
            // The scan schedule itself and `Main` are temporarily removed from
            // `Schedules` while they run (`World::schedule_scope`). The scan
            // schedule is never scanned, and `Main` is scanned by `finish()`
            // and helper calls when present, so neither should make the
            // fingerprint look changed during the startup scan.
            let schedule_name = format!("{label:?}");
            if schedule_name == "ParamConflictScan" || schedule_name == "Main" {
                continue;
            }
            if !scope.allows_schedule(&schedule_name) {
                continue;
            }
            let graph = schedule.graph();
            let mut systems: Vec<String> = graph
                .systems
                .iter()
                .filter_map(|(_, system, conditions)| {
                    let name = system.name().to_string();
                    if !scope.allows_system(&name) {
                        return None;
                    }
                    let cond_names: Vec<String> = conditions
                        .iter()
                        .map(|c| c.condition.name().to_string())
                        .filter(|n| scope.allows_system(n))
                        .collect();
                    Some(format!("{name}({})", cond_names.join(",")))
                })
                .collect();
            systems.sort();

            let mut set_conditions: Vec<String> = Vec::new();
            for (_, _, conditions) in graph.system_sets.iter() {
                for condition in conditions {
                    let name = condition.condition.name().to_string();
                    if scope.allows_system(&name) {
                        set_conditions.push(name);
                    }
                }
            }
            set_conditions.sort();

            entries.push(format!(
                "{schedule_name}|{}|{}",
                systems.join("+"),
                set_conditions.join("+")
            ));
        }
    }
    entries.sort();
    let mut hasher = DefaultHasher::new();
    entries.hash(&mut hasher);
    scope.hash(&mut hasher);
    hasher.finish()
}

// ---------------------------------------------------------------------------
// Scan implementation
// ---------------------------------------------------------------------------

fn scan_world_inner(world: &mut World, scope: &ScanScope) -> ParamConflictReport {
    let mut report = ParamConflictReport::default();
    if world.get_resource::<Schedules>().is_none() {
        return report;
    }

    let mut missing_debug_names = false;

    world.resource_scope::<Schedules, _>(|world, mut schedules| {
        for (label, schedule) in schedules.iter_mut() {
            let schedule_name = format!("{label:?}");
            if schedule_name == "ParamConflictScan" || !scope.allows_schedule(&schedule_name) {
                continue;
            }
            let graph = schedule.graph();
            if graph.systems.is_initialized() && graph.system_sets.is_initialized() {
                // Already initialized by Bevy; a conflict would already have
                // panicked during that initialization.
                continue;
            }
            report.scanned_schedules.push(schedule_name.clone());

            // --- systems ---
            let system_keys: Vec<_> = graph.systems.iter().map(|(key, _, _)| key).collect();

            for key in system_keys {
                let name = schedule
                    .graph()
                    .systems
                    .get(key)
                    .map(|s| s.name().to_string())
                    .unwrap_or_else(|| "<unknown>".to_string());
                if name.contains("Enable the debug feature") {
                    missing_debug_names = true;
                }
                if !scope.allows_system(&name) {
                    continue;
                }

                let result = catch_init(world, |world| {
                    let sw = schedule
                        .graph_mut()
                        .systems
                        .get_mut(key)
                        .expect("system key collected from same graph");
                    let _access = sw.initialize(world);
                });

                record(&mut report, &schedule_name, &name, ConflictTarget::System, result);

                // --- run conditions on this system ---
                let condition_count = schedule
                    .graph()
                    .systems
                    .get_conditions(key)
                    .map_or(0, |c| c.len());
                for index in 0..condition_count {
                    let cond_name = schedule
                        .graph()
                        .systems
                        .get_conditions(key)
                        .and_then(|c| c.get(index))
                        .map(|c| c.condition.name().to_string())
                        .unwrap_or_else(|| "<condition>".to_string());
                    if cond_name.contains("Enable the debug feature") {
                        missing_debug_names = true;
                    }
                    if !scope.allows_system(&cond_name) {
                        continue;
                    }

                    let result = catch_init(world, |world| {
                        let conditions = schedule
                            .graph_mut()
                            .systems
                            .get_conditions_mut(key)
                            .expect("condition list collected from same graph");
                        let _access = conditions[index].condition.initialize(world);
                    });

                    record(
                        &mut report,
                        &schedule_name,
                        &cond_name,
                        ConflictTarget::SystemCondition,
                        result,
                    );
                }
            }

            // --- run conditions on system sets ---
            let set_keys: Vec<_> = schedule
                .graph()
                .system_sets
                .iter()
                .filter(|(_, _, conds)| !conds.is_empty())
                .map(|(key, _, _)| key)
                .collect();

            for set_key in set_keys {
                let condition_count = schedule
                    .graph()
                    .system_sets
                    .get_conditions(set_key)
                    .map_or(0, |c| c.len());
                for index in 0..condition_count {
                    let cond_name = schedule
                        .graph()
                        .system_sets
                        .get_conditions(set_key)
                        .and_then(|c| c.get(index))
                        .map(|c| c.condition.name().to_string())
                        .unwrap_or_else(|| "<set condition>".to_string());
                    if cond_name.contains("Enable the debug feature") {
                        missing_debug_names = true;
                    }
                    if !scope.allows_system(&cond_name) {
                        continue;
                    }

                    let result = catch_init(world, |world| {
                        let conditions = schedule
                            .graph_mut()
                            .system_sets
                            .get_conditions_mut(set_key)
                            .expect("set condition list collected from same graph");
                        let _access = conditions[index].condition.initialize(world);
                    });

                    record(
                        &mut report,
                        &schedule_name,
                        &cond_name,
                        ConflictTarget::SetCondition,
                        result,
                    );
                }
            }
        }
    });

    if missing_debug_names {
        report.warnings.push(
            "system names are placeholders because Bevy's `debug` feature is disabled; \
             enable `debug` on `bevy_ecs` (or `bevy`) for readable reports"
                .to_string(),
        );
    }

    // Keep reports deterministic for tests and snapshot comparisons.
    report.scanned_schedules.sort();
    report.conflicts.sort_by(|a, b| {
        (&a.schedule, &a.system, a.target).cmp(&(&b.schedule, &b.system, b.target))
    });
    report.other_init_panics.sort_by(|a, b| {
        (&a.schedule, &a.system, a.target).cmp(&(&b.schedule, &b.system, b.target))
    });
    report
}

fn record(
    report: &mut ParamConflictReport,
    schedule: &str,
    system: &str,
    target: ConflictTarget,
    result: Result<(), CapturedPanic>,
) {
    let Err(panic) = result else {
        return;
    };
    let code = classify_conflict(&panic.message);

    match code {
        Some(code) => report.conflicts.push(ParamConflict {
            schedule: schedule.to_string(),
            system: system.to_string(),
            target,
            code,
            message: panic.message,
            location: panic.location,
        }),
        None if is_extract_context_panic(&panic.message) => {
            // Bevy render extract systems initialize `Extract<...>` params by
            // looking up the temporary `MainWorld` resource (`bevy_render::MainWorld`
            // in 0.18/0.19, `bevy_extract::extract_plugin::MainWorld` in 0.20),
            // which only exists while extraction is actually running. Scanning
            // them outside that context panics in `init_state` before any
            // conflict check; this is not an initialization bug in the app.
        }
        None => report.other_init_panics.push(OtherInitPanic {
            schedule: schedule.to_string(),
            system: system.to_string(),
            target,
            message: panic.message,
            location: panic.location,
        }),
    }
}

/// Panics raised by `Extract<...>` params when initialized outside the
/// extraction window (no `MainWorld` resource in the render world).
fn is_extract_context_panic(message: &str) -> bool {
    message.contains("Requested resource")
        && message.contains("MainWorld")
        && message.contains("does not exist")
}

fn classify_conflict(message: &str) -> Option<&'static str> {
    if message.contains("error[B0001]") {
        Some("error[B0001]")
    } else if message.contains("error[B0002]") {
        Some("error[B0002]")
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Panic hook: capture for scans + fallback for unscanned paths
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Captured {
    location: Option<String>,
}

#[derive(Debug)]
struct CapturedPanic {
    message: String,
    location: Option<String>,
}

thread_local! {
    static CAPTURE: RefCell<Option<Captured>> = const { RefCell::new(None) };
    static SUPPRESS_FALLBACK: Cell<bool> = const { Cell::new(false) };
}

static HOOK_ONCE: Once = Once::new();
static UNCAUGHT: Mutex<Vec<UncaughtParamConflict>> = Mutex::new(Vec::new());

fn uncaught_lock() -> std::sync::MutexGuard<'static, Vec<UncaughtParamConflict>> {
    UNCAUGHT.lock().unwrap_or_else(|e| e.into_inner())
}

/// Returns all B0001/B0002 panics recorded by the fallback hook.
pub fn uncaught_param_conflicts() -> Vec<UncaughtParamConflict> {
    install_panic_capture_hook();
    uncaught_lock().clone()
}

/// Returns and clears all B0001/B0002 panics recorded by the fallback hook.
pub fn take_uncaught_param_conflicts() -> Vec<UncaughtParamConflict> {
    install_panic_capture_hook();
    std::mem::take(&mut *uncaught_lock())
}

/// Clears the fallback list.
pub fn clear_uncaught_param_conflicts() {
    install_panic_capture_hook();
    uncaught_lock().clear();
}

/// Installs a thin panic-hook layer:
///
/// - on the scan thread while inside `catch_init`: records location and
///   suppresses the default panic print (the scan reports it instead)
/// - for our own summary panic (`SUPPRESS_FALLBACK`): forwards without recording
/// - for any other B0001/B0002 panic: records it in the fallback list, prints a
///   short "outside scanned schedules" line, then forwards to the previous hook
/// - anything else: forwards untouched
fn install_panic_capture_hook() {
    HOOK_ONCE.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let capturing = CAPTURE.with(|cell| {
                let mut cell = cell.borrow_mut();
                if let Some(captured) = cell.as_mut() {
                    captured.location = info
                        .location()
                        .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
                    true
                } else {
                    false
                }
            });
            if capturing {
                return;
            }

            if SUPPRESS_FALLBACK.with(|flag| flag.replace(false)) {
                previous(info);
                return;
            }

            let message = panic_message(info.payload());
            if let Some(code) = classify_conflict(&message) {
                let location = info
                    .location()
                    .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
                let thread = std::thread::current()
                    .name()
                    .unwrap_or("<unnamed>")
                    .to_string();
                eprintln!(
                    "[param-conflict-probe] uncaught system parameter conflict ({code}) \
                     outside scanned schedules{}: {message}",
                    location
                        .as_deref()
                        .map(|l| format!(" at {l}"))
                        .unwrap_or_default()
                );
                uncaught_lock().push(UncaughtParamConflict {
                    code,
                    message,
                    location,
                    thread,
                });
            }
            previous(info);
        }));
    });
}

fn suppress_fallback_and_panic(message: String) -> ! {
    SUPPRESS_FALLBACK.with(|flag| flag.set(true));
    panic!("{message}");
}

fn catch_init(world: &mut World, f: impl FnOnce(&mut World)) -> Result<(), CapturedPanic> {
    install_panic_capture_hook();
    CAPTURE.with(|cell| *cell.borrow_mut() = Some(Captured::default()));
    let result = catch_unwind(AssertUnwindSafe(|| f(world)));
    let captured = CAPTURE.with(|cell| cell.borrow_mut().take()).unwrap_or_default();
    match result {
        Ok(()) => Ok(()),
        Err(payload) => Err(CapturedPanic {
            message: panic_message(&*payload),
            location: captured.location,
        }),
    }
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else if let Some(s) = payload.downcast_ref::<&'static str>() {
        (*s).to_string()
    } else {
        "<non-string panic payload>".to_string()
    }
}
