//! Jobs: list, detail, progress fragment (memory only) and cooperative cancel.

use askama::Template;
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, State};
use axum::response::Response;
use removarr_domain::ids::{JobId, PlanId};
use removarr_domain::jobs::JobOutcome;
use removarr_jobs::{CancelResult, JobProgress};

use super::dashboard::{JobRow, job_row};
use super::{Cmd, Ctx, iso, render, see_other_flash};
use crate::error::WebError;
use crate::forms;
use crate::state::AppState;

#[derive(Debug, Clone)]
pub struct JobView {
    pub row: JobRow,
    pub lane: String,
    pub done: u64,
    pub total: u64,
    pub current: String,
    pub warnings: Vec<WarningRow>,
    /// One sentence for the actions refused only because another action of the plan was.
    pub collateral: String,
    /// Plan run by an execution or simulation job.
    pub plan: Option<String>,
    pub enqueued_at: String,
    pub started_at: String,
    pub finished_at: String,
    pub cancellable: bool,
    pub cancel_requested: bool,
    pub outcome: String,
    /// Keep polling (`hx-trigger="every 2s"`) only while the job is active.
    pub active: bool,
}

/// A job warning in the request language: a refused action names its translated blockers,
/// each with the runner's detail; anything else is shown as received.
#[derive(Debug, Clone)]
pub struct WarningRow {
    pub text: String,
    /// `(translated blocker, detail)`.
    pub reasons: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct JobsView {
    pub jobs: Vec<JobRow>,
}

#[derive(Debug, Template)]
#[template(path = "pages/jobs.html")]
pub struct JobsPage<'a> {
    pub ctx: &'a Ctx,
    pub v: &'a JobsView,
}

#[derive(Debug, Template)]
#[template(path = "fragments/jobs.html")]
pub struct JobsFragment<'a> {
    pub ctx: &'a Ctx,
    pub v: &'a JobsView,
}

#[derive(Debug, Template)]
#[template(path = "pages/job.html")]
pub struct JobPage<'a> {
    pub ctx: &'a Ctx,
    pub v: &'a JobView,
}

#[derive(Debug, Template)]
#[template(path = "fragments/job.html")]
pub struct JobFragment<'a> {
    pub ctx: &'a Ctx,
    pub v: &'a JobView,
}

/// Stage texts written by the job workflow and their translation keys (the stored text is
/// kept; an unknown stage is shown as received).
pub(crate) const STAGES: &[(&str, &str)] = &[
    ("scanning roots and services", "job_stage.scan"),
    (
        "refreshing from the API (no disk access)",
        "job_stage.refresh",
    ),
    ("evaluating with ARR", "job_stage.evaluate"),
    ("reading ARR quality data", "job_stage.media"),
    ("comparing content", "job_stage.verify"),
    ("simulating the plan", "job_stage.simulate"),
    ("executing the plan", "job_stage.execute"),
    ("phase 1: consolidations", "job_stage.auto_consolidations"),
    ("phase 2: deletions", "job_stage.auto_deletions"),
    ("rescan of mutated roots", "job_stage.auto_rescan"),
];

/// Plan of an execution job, from its label (the dedupe key `exec:<plan id>:<simulate>`):
/// the validated plan id and whether the run is a simulation.
pub(crate) fn job_plan(label: &str) -> Option<(PlanId, bool)> {
    let (id, simulate) = label.strip_prefix("exec:")?.rsplit_once(':')?;
    let simulate = match simulate {
        "true" => true,
        "false" => false,
        _ => return None,
    };
    forms::plan_id(id).ok().map(|p| (p, simulate))
}

impl Ctx {
    /// Translated title of a job from its label; an unknown label is shown as received.
    #[must_use]
    pub fn job_title(&self, label: &str) -> String {
        if let Some((plan, simulate)) = job_plan(label) {
            let id = plan.to_string();
            let short = id.get(..8).unwrap_or(&id);
            let key = if simulate {
                "jobs.title.simulate"
            } else {
                "jobs.title.execute"
            };
            return self.tr.fmt(key, &[("plan", short)]);
        }
        let (head, tail) = label.split_once(':').unwrap_or((label, ""));
        let key = match (head, tail.is_empty()) {
            ("scan", true) => "jobs.title.scan",
            ("recover", true) => "jobs.title.recover",
            ("refresh", false) => return self.tr.fmt("jobs.title.refresh", &[("service", tail)]),
            ("evaluate", false) => "jobs.title.evaluate",
            ("verify", false) => "jobs.title.verify",
            ("auto", false) => "jobs.title.auto",
            _ => return label.to_string(),
        };
        self.tr.t(key).to_string()
    }

    /// Translated stage of a job; an unknown stage is shown as received.
    #[must_use]
    pub fn job_stage(&self, stage: &str) -> String {
        STAGES
            .iter()
            .find(|(s, _)| *s == stage)
            .map_or_else(|| stage.to_string(), |(_, k)| self.tr.t(k).to_string())
    }
}

/// A warning of an execution job as written by the workflow:
/// `action <i> (<Kind>) not executed: <Code>: <detail>; ...` or `action <i> (<Kind>): <Outcome>`.
/// Returns the index, the translated row, and whether the action was refused only because
/// another action of its plan was.
fn action_warning(ctx: &Ctx, w: &str) -> Option<(u32, WarningRow, bool)> {
    let (index, rest) = w.strip_prefix("action ")?.split_once(" (")?;
    let index: u32 = index.parse().ok()?;
    let (kind, rest) = rest.split_once(')')?;
    let kind = ctx.coded("kind", kind);
    let index_text = index.to_string();
    let row = |outcome: &str, reasons: Vec<(String, String)>| WarningRow {
        text: ctx.tr.fmt(
            "jobs.warning_action",
            &[
                ("index", index_text.as_str()),
                ("kind", kind.as_str()),
                ("outcome", outcome),
            ],
        ),
        reasons,
    };
    let Some(list) = rest.strip_prefix(" not executed: ") else {
        let outcome = rest.strip_prefix(": ")?;
        let label = ctx
            .tr
            .get(&format!("outcome.{}", super::snake(outcome)))
            .map_or_else(|| outcome.to_string(), str::to_string);
        return Some((index, row(&label, Vec::new()), false));
    };
    // `(code, detail)`; a detail may itself contain "; ", so a segment that does not start
    // with a known blocker code continues the previous detail.
    let mut found: Vec<(String, String)> = Vec::new();
    for seg in list.split("; ") {
        let code = seg.split_once(": ").filter(|(c, _)| {
            ctx.tr
                .get(&format!("blocker.{}", super::snake(c)))
                .is_some()
        });
        match code {
            Some((c, d)) => found.push((c.to_string(), d.to_string())),
            None => match found.last_mut() {
                Some(last) => {
                    last.1.push_str("; ");
                    last.1.push_str(seg);
                }
                None => found.push((seg.to_string(), String::new())),
            },
        }
    }
    let collateral = !found.is_empty()
        && found
            .iter()
            .all(|(_, d)| removarr_reporting::explain::collateral(d));
    let reasons = found
        .iter()
        .map(|(c, d)| (ctx.coded("blocker", c), d.clone()))
        .collect();
    let outcome = ctx.tr.t("outcome.not_executed");
    Some((index, row(outcome, reasons), collateral))
}

/// Translated warnings; the actions refused only because another action of the plan was are
/// summed up in one sentence naming the refused ones.
fn warnings(ctx: &Ctx, raw: &[String]) -> (Vec<WarningRow>, String) {
    let parsed: Vec<_> = raw.iter().map(|w| (w, action_warning(ctx, w))).collect();
    let causes: Vec<String> = parsed
        .iter()
        .filter_map(|(w, p)| match p {
            Some((i, _, false)) if w.contains(" not executed: ") => {
                let kind = w.split_once(" (").and_then(|(_, r)| r.split_once(')'));
                Some(format!(
                    "#{i} ({})",
                    ctx.coded("kind", kind.map_or("", |k| k.0))
                ))
            }
            _ => None,
        })
        .collect();
    let mut rows = Vec::new();
    let mut collateral = 0usize;
    for (w, p) in parsed {
        match p {
            Some((_, _, true)) if !causes.is_empty() => collateral += 1,
            Some((_, row, _)) => rows.push(row),
            None => rows.push(WarningRow {
                text: if w == "interrupted by a restart" {
                    ctx.tr.t("jobs.warning_interrupted").to_string()
                } else {
                    w.clone()
                },
                reasons: Vec::new(),
            }),
        }
    }
    let sentence = if collateral > 0 {
        ctx.tn("plan.collateral", collateral)
            .replace("{causes}", &causes.join(", "))
    } else {
        String::new()
    };
    (rows, sentence)
}

fn view(ctx: &Ctx, p: &JobProgress) -> JobView {
    use removarr_domain::jobs::JobStatus as S;
    let active = matches!(p.status, S::Queued | S::Running);
    let (warnings, collateral) = warnings(ctx, &p.warnings);
    JobView {
        row: job_row(p),
        lane: format!("{:?}", p.lane),
        done: p.done,
        total: p.total,
        current: p.current.clone().unwrap_or_default(),
        warnings,
        collateral,
        plan: job_plan(&p.label).map(|(id, _)| id.to_string()),
        enqueued_at: iso(p.enqueued_at.as_millis()),
        started_at: p.started_at.map(|t| iso(t.as_millis())).unwrap_or_default(),
        finished_at: p
            .finished_at
            .map(|t| iso(t.as_millis()))
            .unwrap_or_default(),
        cancellable: active && !p.cancel_requested,
        cancel_requested: p.cancel_requested,
        // The failure message stays in the logs: only the status and class are shown.
        outcome: match &p.outcome {
            Some(JobOutcome::Failed { class, .. }) => format!("Failed ({class:?})"),
            Some(o) => format!("{:?}", o.status()),
            None => String::new(),
        },
        active,
    }
}

fn id_of(path: Result<Path<String>, PathRejection>) -> Result<JobId, WebError> {
    let Path(raw) = path.map_err(|_| WebError::not_found())?;
    forms::job_id(&raw).map_err(|_| WebError::not_found())
}

/// `GET /jobs`: active and recently finished jobs (memory).
pub async fn list(ctx: Ctx, State(s): State<AppState>) -> Result<Response, WebError> {
    let v = JobsView {
        jobs: s.jobs.status().jobs.iter().map(job_row).collect(),
    };
    Ok(render(
        &ctx,
        &JobsPage { ctx: &ctx, v: &v },
        &JobsFragment { ctx: &ctx, v: &v },
    ))
}

/// `GET /jobs/{id}` (memory; jobs older than the in-memory window are not shown).
pub async fn show(
    ctx: Ctx,
    State(s): State<AppState>,
    path: Result<Path<String>, PathRejection>,
) -> Result<Response, WebError> {
    let p = s
        .jobs
        .progress(id_of(path)?)
        .ok_or_else(WebError::not_found)?;
    let v = view(&ctx, &p);
    Ok(render(
        &ctx,
        &JobPage { ctx: &ctx, v: &v },
        &JobFragment { ctx: &ctx, v: &v },
    ))
}

/// `GET /jobs/{id}/progress`: the progress fragment, always a fragment.
pub async fn progress(
    ctx: Ctx,
    State(s): State<AppState>,
    path: Result<Path<String>, PathRejection>,
) -> Result<Response, WebError> {
    let p = s
        .jobs
        .progress(id_of(path)?)
        .ok_or_else(WebError::not_found)?;
    let v = view(&ctx, &p);
    let f = JobFragment { ctx: &ctx, v: &v };
    Ok(render(&ctx, &f, &f))
}

/// `POST /jobs/{id}/cancel`: a running job stops at its next safe checkpoint (a mutation step
/// is never dropped).
pub async fn cancel(
    Cmd(ctx): Cmd,
    State(s): State<AppState>,
    path: Result<Path<String>, PathRejection>,
) -> Result<Response, WebError> {
    let id = id_of(path)?;
    match s.jobs.cancel(id).await? {
        CancelResult::NotFound => Err(WebError::not_found()),
        CancelResult::CancelledQueued | CancelResult::Requested | CancelResult::NotActive => {
            Ok(see_other_flash(&ctx, &format!("/jobs/{id}"), "job_cancel"))
        }
    }
}
