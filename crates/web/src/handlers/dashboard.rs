//! `GET /`: dashboard (architecture 12.2 `DashboardVm`). Reads the read model and the job
//! runner's memory; touches no root.

use askama::Template;
use axum::extract::State;
use axum::response::Response;
use removarr_jobs::{JobProgress, RecoveryStatus};
use removarr_reporting::{DashboardInputs, DashboardVm};

use super::{Ctx, bytes, category_key, iso, render, severity_look};
use crate::error::WebError;
use crate::state::{AppState, PathMapRow};

#[derive(Debug, Clone)]
pub struct CategoryRow {
    pub slug: &'static str,
    pub label: &'static str,
    pub count: u64,
    pub severity: &'static str,
    pub size: String,
    pub level: &'static str,
    pub icon: &'static str,
    pub severity_key: &'static str,
    /// Items of this category that are critical (the urgency counts these, not `count`).
    pub critical: u64,
}

/// One line of the urgency card: its text, plus links to what it counts.
#[derive(Debug, Clone)]
pub struct ReasonRow {
    pub text: String,
    /// `(href, label, count)`.
    pub links: Vec<(String, String, Option<u64>)>,
}

#[derive(Debug, Clone)]
pub struct JobRow {
    pub id: String,
    pub label: String,
    pub status: String,
    pub stage: String,
    pub done: u64,
    pub total: u64,
}

#[derive(Debug, Clone)]
pub struct ServiceRow {
    pub name: String,
    pub state: &'static str,
    pub version: Option<String>,
    pub current: bool,
    /// css class of the state badge and its glyph (never colour alone).
    pub level: &'static str,
    pub icon: &'static str,
    pub observed_at: String,
    /// A configured service that is not Ok: its card unfolds into the details below.
    pub problem: bool,
    /// Sanitized reason recorded with the state (an unreachable service), if any.
    pub detail: Option<String>,
    /// What to check, for this state.
    pub help: Option<String>,
    /// Issue page that lists what this state is about, if any: `(href, label)`.
    pub issues_link: Option<(String, String)>,
    /// qBittorrent mapping errors: which paths fail, why, and the configured mappings.
    pub mapping: Option<MappingView>,
}

/// What a `mapping_errors` card unfolds into (texts already translated).
#[derive(Debug, Clone)]
pub struct MappingView {
    /// How many torrents cannot be mapped.
    pub summary: String,
    pub prefixes: Vec<PrefixRow>,
    /// Prefixes left out of the list, if any.
    pub more: Option<String>,
    /// `(qBittorrent prefix, where it lands in removarr)`.
    pub rules: Vec<(String, String)>,
    /// The failing paths are unknown until the next scan (a `mapping_errors` state without them).
    pub rescan: bool,
}

#[derive(Debug, Clone)]
pub struct PrefixRow {
    pub prefix: String,
    /// Path field and torrent count, e.g. "save path, 3 torrents".
    pub what: String,
    pub why: String,
    pub fix: String,
}

/// The configured mappings, as `(qBittorrent prefix, where it lands in removarr)`.
fn mapping_rules(ctx: &Ctx, rules: &[PathMapRow]) -> Vec<(String, String)> {
    rules
        .iter()
        .map(|r| {
            let target = if r.parent_of_roots {
                ctx.tr
                    .fmt("service.mapping.parent_of", &[("roots", &r.target)])
            } else {
                r.target.clone()
            };
            (r.service_prefix.clone(), target)
        })
        .collect()
}

/// What the qBittorrent card unfolds into when the service answers but some torrents are
/// listed as unmapped (their path lands in no scanned folder): the count and the mappings.
fn unmapped_view(ctx: &Ctx, unmapped: u64, rules: &[PathMapRow]) -> MappingView {
    MappingView {
        summary: ctx.tn("service.mapping.unmapped_items", unmapped),
        prefixes: Vec::new(),
        more: None,
        rules: mapping_rules(ctx, rules),
        rescan: false,
    }
}

fn mapping_view(
    ctx: &Ctx,
    m: &removarr_reporting::MappingErrorsVm,
    rules: &[PathMapRow],
) -> MappingView {
    let prefixes = m
        .prefixes
        .iter()
        .map(|p| {
            let field = match p.field.as_str() {
                "save_path" => ctx.tr.t("service.mapping.field.save_path").to_string(),
                "download_path" => ctx.tr.t("service.mapping.field.download_path").to_string(),
                "content_path" => ctx.tr.t("service.mapping.field.content_path").to_string(),
                "file" => ctx.tr.t("service.mapping.field.file").to_string(),
                other => other.to_string(),
            };
            let (why, fix) = if p.fault == "invalid" {
                (
                    ctx.tr
                        .fmt("service.mapping.fault.invalid", &[("reason", &p.reason)]),
                    ctx.tr.t("service.mapping.fix.invalid").to_string(),
                )
            } else {
                (
                    ctx.tr.t("service.mapping.fault.no_rule").to_string(),
                    ctx.tr
                        .fmt("service.mapping.fix.no_rule", &[("prefix", &p.prefix)]),
                )
            };
            PrefixRow {
                prefix: p.prefix.clone(),
                what: format!(
                    "{field}, {}",
                    ctx.tn("service.mapping.torrents_using", p.torrents)
                ),
                why,
                fix,
            }
        })
        .collect();
    MappingView {
        summary: ctx.tn("service.mapping.torrents", m.torrents),
        prefixes,
        more: (m.more > 0).then(|| ctx.tn("service.mapping.more", m.more)),
        rules: mapping_rules(ctx, rules),
        rescan: true,
    }
}

fn service_state_key(k: &str) -> &'static str {
    match k {
        "ok" => "service.ok",
        "unavailable" => "service.unavailable",
        "auth_rejected" => "service.auth_rejected",
        "not_configured" => "service.not_configured",
        "mapping_errors" => "service.mapping_errors",
        _ => "service.unknown",
    }
}

fn service_help_key(k: &str) -> &'static str {
    match k {
        "unavailable" => "service.help.unavailable",
        "auth_rejected" => "service.help.auth_rejected",
        "mapping_errors" => "service.help.mapping_errors",
        _ => "service.help.unknown",
    }
}

fn reason_key(k: &str) -> &'static str {
    match k {
        "critical_issues" => "reason.critical_issues",
        "warning_issues" => "reason.warning_issues",
        "auto_paused" => "reason.auto_paused",
        "recovery_pending" => "reason.recovery_pending",
        "scan_incomplete" => "reason.scan_incomplete",
        "scan_missing" => "reason.scan_missing",
        "scan_stale" => "reason.scan_stale",
        "service_not_ok" => "reason.service_not_ok",
        "torrents_left_stopped" => "reason.torrents_left_stopped",
        _ => "reason.other",
    }
}

/// Dashboard view: the read model plus formatted values and memory-only runtime facts.
#[derive(Debug, Clone)]
pub struct DashboardView {
    pub vm: DashboardVm,
    pub categories: Vec<CategoryRow>,
    pub reasons: Vec<ReasonRow>,
    pub services: Vec<ServiceRow>,
    pub potential: String,
    pub shared: String,
    pub logical: String,
    pub allocated: String,
    pub overlap: String,
    /// Configured services that accept a refresh / that accept a rescan plan.
    pub refreshable: Vec<&'static str>,
    pub rescannable: Vec<&'static str>,
    pub last_scan: Option<String>,
    pub jobs: Vec<JobRow>,
    pub auto_paused: Option<String>,
    /// i18n key of the recovery state.
    pub recovery_key: &'static str,
    pub recovery_needs_manual: bool,
    pub next_scan: Option<String>,
    /// css class of the urgency badge: `ok`, `warn` or `crit`.
    pub urgency_class: &'static str,
}

#[derive(Debug, Template)]
#[template(path = "pages/dashboard.html")]
pub struct DashboardPage<'a> {
    pub ctx: &'a Ctx,
    pub v: &'a DashboardView,
}

#[derive(Debug, Template)]
#[template(path = "fragments/dashboard.html")]
pub struct DashboardFragment<'a> {
    pub ctx: &'a Ctx,
    pub v: &'a DashboardView,
}

fn sev(s: removarr_domain::issue::Severity) -> &'static str {
    match s {
        removarr_domain::issue::Severity::Critical => "critical",
        removarr_domain::issue::Severity::Warning => "warning",
        removarr_domain::issue::Severity::Info => "info",
    }
}

pub(crate) fn job_row(p: &JobProgress) -> JobRow {
    JobRow {
        id: p.id.to_string(),
        label: p.label.clone(),
        status: format!("{:?}", p.status),
        stage: p.stage.clone().unwrap_or_default(),
        done: p.done,
        total: p.total,
    }
}

pub async fn show(ctx: Ctx, State(s): State<AppState>) -> Result<Response, WebError> {
    let status = s.jobs.status();
    let recovery_pending = matches!(
        status.recovery,
        RecoveryStatus::Pending { .. } | RecoveryStatus::NeedsManual
    );
    let inputs = DashboardInputs {
        scan_interval_minutes: s.settings.scan_interval_minutes,
        auto_enabled: status.auto_enabled,
        dry_run: s.settings.dry_run,
        recovery_pending,
        // The runner keeps no persisted left-stopped set (handoff 15 gap); the read model adds
        // unfinished intents itself.
        torrents_left_stopped: 0,
        live_services: None,
    };
    let vm = s.read.dashboard(&inputs).await?;
    let categories = vm
        .categories
        .iter()
        .map(|c| CategoryRow {
            slug: c.category.as_str(),
            label: ctx.tr.t(category_key(c.category)),
            count: c.count,
            severity: sev(c.max_severity),
            size: bytes(c.logical_bytes),
            level: severity_look(sev(c.max_severity)).0,
            icon: severity_look(sev(c.max_severity)).1,
            severity_key: severity_look(sev(c.max_severity)).2,
            critical: c.critical,
        })
        .collect();
    let reasons = vm
        .urgency
        .reasons
        .iter()
        .map(|r| {
            let key = reason_key(r.key);
            let text = match r.count {
                Some(n) => ctx.tn(key, n),
                None => ctx.tr.t(key).to_string(),
            };
            let links = match r.key {
                "critical_issues" => vm
                    .categories
                    .iter()
                    .filter(|c| c.critical > 0)
                    .map(|c| {
                        (
                            format!("/issues/{}?severity=critical", c.category.as_str()),
                            ctx.tr.t(category_key(c.category)).to_string(),
                            Some(c.critical),
                        )
                    })
                    .collect(),
                "service_not_ok" => vm
                    .services
                    .iter()
                    .filter(|x| x.problem)
                    .map(|x| (format!("#service-{}", x.service), x.service.clone(), None))
                    .collect(),
                _ => Vec::new(),
            };
            ReasonRow { text, links }
        })
        .collect();
    // Torrents listed as unmapped while qBittorrent itself is fine: the card still shows them.
    let unmapped = vm
        .categories
        .iter()
        .find(|c| c.category == removarr_domain::issue::IssueCategory::UnmappedTorrent)
        .map_or(0, |c| c.count);
    let services = vm
        .services
        .iter()
        .map(|x| {
            let extra = x.service == "qbittorrent" && x.mapping.is_none() && unmapped > 0;
            (x, extra)
        })
        .map(|(x, extra)| ServiceRow {
            name: x.service.clone(),
            state: ctx.tr.t(service_state_key(x.state_key)),
            version: x.version.clone(),
            current: x.current,
            level: match x.state_key {
                "ok" => "ok",
                "not_configured" | "unknown" => "info",
                _ => "warn",
            },
            icon: match x.state_key {
                "ok" => "check-circle",
                "not_configured" | "unknown" => "info-circle",
                _ => "alert-triangle",
            },
            observed_at: x.observed_at_iso.clone(),
            problem: x.problem || extra,
            detail: x.detail.clone().filter(|_| x.state_key == "unavailable"),
            help: if extra && !x.problem {
                Some(ctx.tr.t("service.help.unmapped_torrents").to_string())
            } else {
                x.problem
                    .then(|| ctx.tr.t(service_help_key(x.state_key)).to_string())
            },
            issues_link: (x.state_key == "mapping_errors" || extra).then(|| {
                let c = removarr_domain::issue::IssueCategory::UnmappedTorrent;
                (
                    format!("/issues/{}", c.as_str()),
                    ctx.tr.t(category_key(c)).to_string(),
                )
            }),
            mapping: match &x.mapping {
                Some(m) => Some(mapping_view(&ctx, m, &s.settings.qbit_path_map)),
                None if extra => Some(unmapped_view(&ctx, unmapped, &s.settings.qbit_path_map)),
                None => None,
            },
        })
        .collect();
    let view = DashboardView {
        reasons,
        services,
        potential: bytes(vm.space.potential_bytes),
        shared: bytes(vm.space.shared_bytes),
        logical: bytes(vm.space.logical_bytes),
        allocated: bytes(vm.space.unique_allocated_bytes),
        overlap: bytes(vm.space.potential_overlap_excluded_bytes),
        refreshable: s
            .settings
            .configured_services
            .iter()
            .map(|k| k.as_str())
            .collect(),
        rescannable: s
            .settings
            .configured_services
            .iter()
            .filter(|k| **k != removarr_domain::session::ServiceKind::Qbittorrent)
            .map(|k| k.as_str())
            .collect(),
        last_scan: vm
            .last_scan
            .as_ref()
            .and_then(|s| s.finished_at_iso.clone()),
        categories,
        jobs: status.jobs.iter().map(job_row).collect(),
        auto_paused: status.auto_paused.clone(),
        recovery_key: match status.recovery {
            RecoveryStatus::Clean => "recovery.clean",
            RecoveryStatus::Unknown => "recovery.unknown",
            RecoveryStatus::Pending { .. } => "recovery.pending",
            RecoveryStatus::NeedsManual => "recovery.needs_manual",
        },
        recovery_needs_manual: status.recovery == RecoveryStatus::NeedsManual,
        next_scan: status.next_scan.map(|t| iso(t.as_millis())),
        urgency_class: match vm.urgency.level {
            removarr_reporting::Urgency::Green => "ok",
            removarr_reporting::Urgency::Orange => "warn",
            removarr_reporting::Urgency::Red => "crit",
        },
        vm,
    };
    Ok(render(
        &ctx,
        &DashboardPage {
            ctx: &ctx,
            v: &view,
        },
        &DashboardFragment {
            ctx: &ctx,
            v: &view,
        },
    ))
}
