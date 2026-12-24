//! `GET /help`: the glossary. Every notion, level, category, action, command, blocker and plan
//! status with a short definition. `q` filters the entries on the server, ignoring case and
//! accents, so the search works as a plain form and live through HTMX.

use askama::Template;
use axum::extract::Query;
use axum::extract::rejection::QueryRejection;
use axum::response::Response;
use removarr_domain::issue::IssueCategory;

use super::{Ctx, category_key, render};
use crate::error::WebError;
use crate::forms::{self, MAX_SEARCH_CHARS};

/// General notions: `help.term.<slug>` and `help.def.<slug>`.
const BASICS: [&str; 26] = [
    "scan",
    "issue",
    "plan",
    "preview",
    "dry_run",
    "live",
    "auto_mode",
    "roots",
    "completed_root",
    "incomplete_root",
    "media_root",
    "path_map",
    "hardlink",
    "inode",
    "torrent",
    "arr",
    "jellyfin",
    "ffprobe",
    "evidence",
    "potential_gain",
    "shared_space",
    "ignore",
    "job",
    "capabilities",
    "host_fix",
    "risk_tier",
];

/// Risk tiers of plan actions (`tier.<slug>`, `help.tier.<slug>`).
const TIERS: [&str; 5] = ["t1", "t2", "t3", "t4", "t5"];

/// qBittorrent torrent states as shown on the issue pages (`torrent_state.<slug>`,
/// `help.torrent_state.<slug>`; the slug is the snake case of the qBittorrent state).
pub(crate) const TORRENT_STATES: [&str; 21] = [
    "uploading",
    "stalled_up",
    "paused_up",
    "stopped_up",
    "queued_up",
    "forced_up",
    "checking_up",
    "downloading",
    "stalled_dl",
    "paused_dl",
    "stopped_dl",
    "queued_dl",
    "forced_dl",
    "checking_dl",
    "meta_dl",
    "forced_meta_dl",
    "allocating",
    "checking_resume_data",
    "moving",
    "missing_files",
    "error",
];

/// Labels shown on the issue rows: (slug, term key); definitions are `help.def.<slug>` or
/// `help.severity.<slug>`.
const LEVELS: [(&str, &str, &str); 6] = [
    ("critical", "severity.critical", "help.severity.critical"),
    ("warning", "severity.warning", "help.severity.warning"),
    ("info", "severity.info", "help.severity.info"),
    ("blocker", "help.term.blocker", "help.def.blocker"),
    ("incomplete", "state.incomplete", "help.def.incomplete"),
    ("advice", "help.term.advice", "help.def.advice"),
];

/// Issue actions (`action.<slug>`, `help.action.<slug>`).
const ACTIONS: [&str; 7] = [
    "consolidate",
    "delete",
    "delete_replaced",
    "cleanup_stalled",
    "fix_mode",
    "replace_release",
    "remove_queue_item",
];

/// Buttons (`command.<slug>`, `help.command.<slug>`).
const COMMANDS: [&str; 11] = [
    "scan",
    "preview",
    "create_plan",
    "approve",
    "execute",
    "discard",
    "selection_total",
    "evaluate",
    "verify_content",
    "ignore",
    "restore",
];

/// Blocker codes (`blocker.<slug>`, `help.blocker.<slug>`).
const BLOCKERS: [&str; 39] = [
    "scan_incomplete",
    "scan_error_under",
    "service_unavailable",
    "service_not_configured",
    "mapping_error",
    "unmapped_torrents",
    "torrent_protected_state",
    "torrent_references_target",
    "sample",
    "recent",
    "ignored",
    "arr_missing",
    "arr_ambiguous",
    "arr_rejected",
    "arr_not_upgrade_evidence",
    "coverage_incomplete",
    "duration_mismatch",
    "audio_language_missing",
    "edition_mismatch",
    "permission_denied",
    "cross_device",
    "failed_consolidation",
    "import_in_progress",
    "content_differs",
    "duplicate_target",
    "media_root_deletion",
    "capability_disabled",
    "not_in_build",
    "dry_run_only",
    "protected_zone",
    "symlink",
    "numbering_mismatch",
    "queue_item_hides_error",
    "release_not_in_search",
    "arr_import_moved",
    "old_coverage_unrecoverable",
    "arr_hardlinks_disabled",
    "changed_since_planning",
    "interrupted",
];

/// Plan statuses (`plan_status.<slug>`, `help.plan_status.<slug>`).
const PLAN_STATUSES: [&str; 11] = [
    "preview",
    "draft",
    "approved",
    "executing",
    "executed",
    "partially_executed",
    "failed",
    "expired",
    "invalidated",
    "discarded",
    "interrupted",
];

/// One glossary section before translation: id, title key, entries (anchor, term, definition).
struct SectionKeys {
    id: &'static str,
    title: &'static str,
    entries: Vec<(String, String, String)>,
}

fn sections() -> Vec<SectionKeys> {
    let keyed = |prefix: &str, def: &str, slugs: &[&str]| -> Vec<(String, String, String)> {
        slugs
            .iter()
            .map(|s| {
                (
                    format!("{prefix}-{s}"),
                    format!("{prefix}.{s}"),
                    format!("{def}.{s}"),
                )
            })
            .collect()
    };
    vec![
        SectionKeys {
            id: "basics",
            title: "help.section.basics",
            entries: BASICS
                .iter()
                .map(|s| {
                    (
                        format!("basic-{s}"),
                        format!("help.term.{s}"),
                        format!("help.def.{s}"),
                    )
                })
                .collect(),
        },
        SectionKeys {
            id: "levels",
            title: "help.section.levels",
            entries: LEVELS
                .iter()
                .map(|(s, t, d)| (format!("level-{s}"), (*t).to_string(), (*d).to_string()))
                .collect(),
        },
        SectionKeys {
            id: "categories",
            title: "help.section.categories",
            entries: IssueCategory::ALL
                .iter()
                .map(|c| {
                    (
                        format!("category-{}", c.as_str()),
                        category_key(*c).to_string(),
                        format!("help.category.{}", c.as_str()),
                    )
                })
                .collect(),
        },
        SectionKeys {
            id: "actions",
            title: "help.section.actions",
            entries: keyed("action", "help.action", &ACTIONS),
        },
        SectionKeys {
            id: "commands",
            title: "help.section.commands",
            entries: keyed("command", "help.command", &COMMANDS),
        },
        SectionKeys {
            id: "blockers",
            title: "help.section.blockers",
            entries: keyed("blocker", "help.blocker", &BLOCKERS),
        },
        SectionKeys {
            id: "plans",
            title: "help.section.plans",
            entries: keyed("plan_status", "help.plan_status", &PLAN_STATUSES),
        },
        SectionKeys {
            id: "tiers",
            title: "help.section.tiers",
            entries: keyed("tier", "help.tier", &TIERS),
        },
        SectionKeys {
            id: "torrent_states",
            title: "help.section.torrent_states",
            entries: keyed("torrent_state", "help.torrent_state", &TORRENT_STATES),
        },
    ]
}

/// Every translation key the glossary uses (checked against both locales by the UI tests).
#[must_use]
pub fn keys() -> Vec<String> {
    let mut out = Vec::new();
    for s in sections() {
        out.push(s.title.to_string());
        for (_, t, d) in s.entries {
            out.push(t);
            out.push(d);
        }
    }
    out
}

/// Lower case without the accents of French and other Latin-1 letters, for matching.
fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'ç' => 'c',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ñ' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ý' | 'ÿ' => 'y',
            '\u{2019}' => '\'',
            c => c,
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct HelpEntry {
    pub id: String,
    pub term: String,
    pub def: String,
}

#[derive(Debug, Clone)]
pub struct HelpSection {
    pub id: &'static str,
    pub title: &'static str,
    pub entries: Vec<HelpEntry>,
}

#[derive(Debug, Clone)]
pub struct HelpView {
    pub q: String,
    /// Sections with at least one matching entry.
    pub sections: Vec<HelpSection>,
    pub count: usize,
    pub total: usize,
}

#[derive(Debug, Template)]
#[template(path = "pages/help.html")]
pub struct HelpPage<'a> {
    pub ctx: &'a Ctx,
    pub v: &'a HelpView,
}

#[derive(Debug, Template)]
#[template(path = "fragments/help.html")]
pub struct HelpFragment<'a> {
    pub ctx: &'a Ctx,
    pub v: &'a HelpView,
}

#[derive(Debug, Default, serde::Deserialize)]
pub struct HelpQueryRaw {
    pub q: Option<String>,
}

/// The translated glossary, keeping only the entries whose term or definition contains `q`.
fn build(ctx: &Ctx, q: &str) -> HelpView {
    let needle = fold(q.trim());
    let mut total = 0;
    let mut count = 0;
    let mut out = Vec::new();
    for s in sections() {
        let entries: Vec<HelpEntry> = s
            .entries
            .iter()
            .map(|(id, t, d)| HelpEntry {
                id: id.clone(),
                term: ctx.tr.t(t).to_string(),
                def: ctx.tr.t(d).to_string(),
            })
            .inspect(|_| total += 1)
            .filter(|e| {
                needle.is_empty()
                    || fold(&e.term).contains(&needle)
                    || fold(&e.def).contains(&needle)
            })
            .collect();
        count += entries.len();
        if !entries.is_empty() {
            out.push(HelpSection {
                id: s.id,
                title: ctx.tr.t(s.title),
                entries,
            });
        }
    }
    HelpView {
        q: q.to_string(),
        sections: out,
        count,
        total,
    }
}

/// `GET /help`.
pub async fn show(
    ctx: Ctx,
    query: Result<Query<HelpQueryRaw>, QueryRejection>,
) -> Result<Response, WebError> {
    let Query(raw) = query.map_err(|_| WebError::invalid("query", "malformed query"))?;
    let q = forms::text(raw.q.as_deref(), "q", MAX_SEARCH_CHARS)?.unwrap_or_default();
    let view = build(&ctx, &q);
    Ok(render(
        &ctx,
        &HelpPage {
            ctx: &ctx,
            v: &view,
        },
        &HelpFragment {
            ctx: &ctx,
            v: &view,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_ignores_case_and_accents() {
        assert_eq!(fold("Élément RÉCENT"), "element recent");
        assert!(fold("Supprimer le fichier remplacé").contains(&fold("REMPLACE")));
    }

    #[test]
    fn every_blocker_and_category_is_listed_once() {
        let k = keys();
        assert_eq!(BLOCKERS.len(), 39);
        for c in IssueCategory::ALL {
            assert_eq!(k.iter().filter(|x| **x == category_key(c)).count(), 1);
        }
        let ids: std::collections::BTreeSet<String> = sections()
            .into_iter()
            .flat_map(|s| s.entries.into_iter().map(|e| e.0))
            .collect();
        assert_eq!(
            ids.len(),
            sections().iter().map(|s| s.entries.len()).sum::<usize>()
        );
    }
}
