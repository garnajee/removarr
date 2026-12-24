//! Issue tabs, details, the ignore list and the read-only selection summary.
//!
//! Search, kind filter, "hide recent", sorting and paging are done in SQL by the read model
//! ([`IssueQuery`]); this module only validates the request and shapes the page. Nothing is
//! preselected: every checkbox starts unchecked.

use std::collections::BTreeSet;

use askama::Template;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum_extra::extract::Form;
use axum_extra::extract::FormRejection;
use removarr_domain::ids::{IssueId, SubjectKey};
use removarr_domain::issue::{IssueCategory, Outcome, Severity};
use removarr_domain::jobs::JobKind;
use removarr_reporting::{IssueListVm, IssueQuery, IssueRowVm, IssueSort, IssueUnitKind};
use removarr_workflows::plans::IssueAction;

use super::{
    Cmd, Ctx, bytes, category_key, parse_form, render, see_other_flash, severity_look, snake,
    url_encode,
};
use crate::error::WebError;
use crate::forms::{
    self, IgnoreForm, KindFilter, ListQuery, ListQueryRaw, MAX_REASON_CHARS, SelectionForm,
    SeverityFilter, SortKey,
};
use crate::state::AppState;

/// Ids resolved per read-model query (bulk commands send up to `MAX_SELECTION`).
const ID_CHUNK: usize = 500;
const DAY_MS: i64 = 86_400_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowView {
    pub id: String,
    pub subject: String,
    pub name: String,
    pub kind: &'static str,
    pub category: &'static str,
    pub age_days: i64,
    pub size: String,
    pub size_bytes: u64,
    pub torrents: usize,
    /// Name of the first known torrent (qBittorrent text, untrusted; empty when none is known).
    pub torrent_name: String,
    /// Further known torrents beyond the first.
    pub torrent_more: usize,
    pub severity: &'static str,
    pub blockers: usize,
    /// Presentation of the severity: css class, glyph id and label key.
    pub level: &'static str,
    pub icon: &'static str,
    pub severity_key: &'static str,
    /// Translated labels of the blockers, "Blocked: a, b +N" (empty without blocker).
    pub blocked_text: String,
    /// The evidence of this item is incomplete (or its completeness is unknown).
    pub incomplete: bool,
    /// True only on the explicit `select_all=1` render, for the rows of the current page.
    pub checked: bool,
    /// What removarr suggests for this item.
    pub advice: Advice,
    /// `arr_queue`: which Sonarr/Radarr queue entry this is (one torrent can have several).
    pub queue_entry: String,
    /// `arr_queue`: the queue status and import state, translated.
    pub queue_status: String,
}

#[derive(Debug, Clone)]
pub struct ActionOption {
    pub value: &'static str,
    pub label: &'static str,
    /// The action removarr suggests (marked in the list, never preselected).
    pub recommended: bool,
}

/// What removarr suggests for one issue: an action, or none, and why (i18n keys).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Advice {
    pub action: Option<IssueAction>,
    /// Label key: the suggested action, `advice.review`, `advice.none` or `advice.blocked`.
    pub label: &'static str,
    /// Key of the one-sentence reason (for a blocked item, the glossary text of its blocker).
    pub why: String,
    /// A refusing blocker holds the item (the row then shows the blocker, not the advice). A
    /// permission item to fix on the server shows both.
    pub blocked: bool,
    /// The action is the usual one, not a certainty: the proposed treatment is "keep, decide
    /// manually", so the choice is yours.
    pub manual: bool,
}

/// The suggestion for an issue: a refusing blocker wins, then the outcome the classifier
/// computed, then the usual action of the category. Advisory only: nothing is preselected.
pub(crate) fn advice(category: IssueCategory, outcome: Outcome, blockers: &[String]) -> Advice {
    use IssueCategory as C;
    let none = |label, why: &str| Advice {
        action: None,
        label,
        why: why.to_string(),
        blocked: false,
        manual: false,
    };
    let act = |a: IssueAction, why: &str| Advice {
        action: Some(a),
        label: action_key(a),
        why: why.to_string(),
        blocked: false,
        manual: false,
    };
    // An entry removarr does not own: neither its mode nor its owner can change from here, the
    // fix is on the server (the item page shows the command).
    if category == C::Permission && blockers.iter().any(|b| b == "PermissionDenied") {
        return none("advice.fix_outside", "advice.why.fix_outside");
    }
    // `ArrHardlinksDisabled` is a warning, not a refusal (domain `has_refusal`).
    if let Some(b) = blockers
        .iter()
        .find(|b| b.split(':').next() != Some("ArrHardlinksDisabled"))
    {
        return Advice {
            action: None,
            label: "advice.blocked",
            why: format!("help.blocker.{}", snake(b)),
            blocked: true,
            manual: false,
        };
    }
    match outcome {
        Outcome::KeepSample => return none("advice.none", "advice.why.keep_sample"),
        Outcome::Consolidate if IssueAction::Consolidate.accepts(category) => {
            return act(IssueAction::Consolidate, "advice.why.consolidate");
        }
        Outcome::DeleteReplaced if IssueAction::DeleteReplaced.accepts(category) => {
            return act(IssueAction::DeleteReplaced, "advice.why.delete_replaced");
        }
        _ => {}
    }
    match category {
        C::IncompleteStalled => act(IssueAction::CleanupStalled, "advice.why.cleanup_stalled"),
        C::IncompleteOrphan | C::OrphanCompleted => {
            act(IssueAction::Delete, "advice.why.delete_orphan")
        }
        C::Junk => act(IssueAction::Delete, "advice.why.delete_junk"),
        C::Duplicate => act(IssueAction::Consolidate, "advice.why.consolidate"),
        C::Permission => act(IssueAction::FixMode, "advice.why.fix_mode"),
        C::ArrQueue => act(IssueAction::RemoveQueueItem, "advice.why.remove_queue_item"),
        C::HardlinkMissing => none("advice.review", "advice.why.hardlink_manual"),
        C::TorrentMissingFiles => none("advice.review", "advice.why.torrent_missing_files"),
        C::UnmappedTorrent => none("advice.review", "advice.why.unmapped_torrent"),
        C::MediaWithoutSource => none("advice.none", "advice.why.media_without_source"),
        C::TorrentProtected => none("advice.none", "advice.why.torrent_protected"),
        C::Symlink => none("advice.none", "advice.why.symlink"),
    }
}

/// Every issue action, in menu order.
const ALL_ACTIONS: [IssueAction; 7] = [
    IssueAction::Consolidate,
    IssueAction::Delete,
    IssueAction::DeleteReplaced,
    IssueAction::CleanupStalled,
    IssueAction::FixMode,
    IssueAction::ReplaceRelease {
        delete_old_media: false,
    },
    IssueAction::RemoveQueueItem,
];

/// True when at least one issue action applies to `category`.
pub(crate) fn has_actions(category: IssueCategory) -> bool {
    ALL_ACTIONS.iter().any(|a| a.accepts(category))
}

/// The advice shown for one issue, consistent with what can be planned:
/// - a category without any action gets its own explanation, never a blocker's "your explicit
///   choice" (there is nothing to choose);
/// - when the proposed treatment is "keep, decide manually", the action is the usual one, not a
///   recommendation made with certainty;
/// - a consolidation backed only by name and size says that the content still has to be checked.
pub(crate) fn issue_advice(
    category: IssueCategory,
    outcome: Outcome,
    blockers: &[String],
    evidence: &[removarr_reporting::EvidenceVm],
) -> Advice {
    if !has_actions(category) {
        return advice(category, outcome, &[]);
    }
    let mut a = advice(category, outcome, blockers);
    if a.action.is_some() && outcome == Outcome::KeepManual && category != IssueCategory::Permission
    {
        a.manual = true;
    }
    let content_checked = evidence.iter().any(|e| e.code == "content.identical");
    let content_compared = evidence.iter().any(|e| e.kind == "content");
    if a.action == Some(IssueAction::Consolidate) && content_compared && !content_checked {
        a.why = "advice.why.consolidate_unverified".to_string();
    }
    a
}

/// Label key of an issue action.
pub(crate) fn action_key(a: IssueAction) -> &'static str {
    match a {
        IssueAction::Consolidate => "action.consolidate",
        IssueAction::Delete => "action.delete",
        IssueAction::DeleteReplaced => "action.delete_replaced",
        IssueAction::CleanupStalled => "action.cleanup_stalled",
        IssueAction::FixMode => "action.fix_mode",
        IssueAction::ReplaceRelease { .. } => "action.replace_release",
        IssueAction::RemoveQueueItem => "action.remove_queue_item",
    }
}

#[derive(Debug, Clone)]
pub struct ListView {
    /// `None` for the ignored view.
    pub category: Option<&'static str>,
    pub title: &'static str,
    pub rows: Vec<RowView>,
    pub total_count: usize,
    pub total_size: String,
    pub page: u32,
    pub pages: u32,
    pub q: String,
    pub sort: &'static str,
    pub dir: &'static str,
    pub kind: &'static str,
    pub hide_recent: bool,
    pub hide_recent_days: u32,
    /// Base URL of this list (`/issues/{category}` or `/ignored`), for the in-place HTMX loads.
    pub base: String,
    /// The action most rows of this page are advised (`None`: no row has an action).
    pub page_advice: Option<&'static str>,
    /// Rows of this page whose advice is `page_advice`.
    pub page_advice_count: usize,
    /// Shown when no row of this page has an advised action: the advice of the first row.
    pub page_fallback: Option<Advice>,
    pub snapshot_at: Option<String>,
    pub actions: Vec<ActionOption>,
    pub prev_url: Option<String>,
    pub next_url: Option<String>,
    pub ignored_mode: bool,
    pub per_page: u32,
    /// The explicit `select_all=1` render: every row of this page is ticked.
    pub select_all: bool,
    pub select_all_url: String,
    pub clear_url: String,
    /// "N on this page | M in this list (size)".
    pub strip: String,
    /// Initial text of the selection bar (server count; the fragment replaces it).
    pub sel_text: String,
    pub hidden_note: Option<String>,
    /// Which empty state to show when there is no row.
    pub empty_key: Option<&'static str>,
    pub on_page: usize,
    pub filters_active: bool,
    pub clear_filters_url: String,
    /// Severity filter: `all`, `critical`, `warning` or `info`.
    pub severity: &'static str,
    /// The rows advised `page_advice` are "keep, decide manually" items: the choice is yours.
    pub page_advice_manual: bool,
    /// Rows of this page whose advice is `page_fallback`.
    pub page_fallback_count: usize,
    /// No advice is shared by two rows of this page: each item says why.
    pub page_varied: bool,
    /// An action can be planned from this page (the category has actions and not every row
    /// of the page is blocked).
    pub can_plan: bool,
    /// Why nothing can be planned here (when `can_plan` is false).
    pub plan_note: &'static str,
    /// The `arr_queue` list explains why one torrent can appear several times.
    pub queue_note: bool,
}

#[derive(Debug, Template)]
#[template(path = "pages/issues.html")]
pub struct IssuesPage<'a> {
    pub ctx: &'a Ctx,
    pub v: &'a ListView,
}

#[derive(Debug, Template)]
#[template(path = "fragments/issues.html")]
pub struct IssuesFragment<'a> {
    pub ctx: &'a Ctx,
    pub v: &'a ListView,
}

#[derive(Debug, Clone)]
pub struct DetailView {
    pub row: IssueRowVm,
    pub view: RowView,
    pub category_label: &'static str,
    pub actions: Vec<ActionOption>,
    pub outcome: String,
    pub first_seen: String,
    /// Estimate of what could be reclaimed (a potential gain, never a promise).
    pub potential: String,
    pub potential_counted: String,
    /// Annex files of a folder unit, as an indented tree relative to the folder.
    pub annex_tree: Vec<AnnexNode>,
    /// Nested lists still open after the last tree node.
    pub annex_close_end: usize,
    /// What stored plans would do (or did) to this item, one row per planned action.
    pub planned: Vec<PlannedRow>,
    /// The server-side fix of a permission item removarr cannot fix itself.
    pub fix: Option<HostFix>,
    /// Evidence, translated.
    pub evidence: Vec<EvidenceLine>,
    /// Paths of the unit: `(shown text, rooted path)`.
    pub paths: Vec<(String, String)>,
    /// An action can be planned for this item.
    pub can_plan: bool,
    /// Why nothing can be planned (when `can_plan` is false).
    pub plan_note: &'static str,
}

/// What is wrong with an entry removarr does not own, and the command to run on the server
/// (removarr never changes an owner, and only the owner of an entry can change its mode).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostFix {
    /// `uid:gid` of the entry, as scanned.
    pub owner: String,
    /// Mode of the entry, octal.
    pub mode: String,
    /// What removarr's identity needs, translated.
    pub need: String,
    /// The shell command, with the path as removarr sees it.
    pub command: String,
}

/// `text` as one `sh` word: single quotes, an embedded `'` written `'\''`.
pub(crate) fn sh_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The server-side fix of a permission item removarr refuses (it does not own the entry), from
/// the owner and mode the scan recorded. `None` for any other item, or when the scan recorded
/// no owner and mode for it.
pub(crate) fn host_fix(
    tr: &crate::i18n::Tr,
    row: &IssueRowVm,
    expected_owner: (u32, u32),
    root_paths: &[(String, String)],
) -> Option<HostFix> {
    if row.category != IssueCategory::Permission
        || !row.blockers.iter().any(|b| b == "PermissionDenied")
    {
        return None;
    }
    let stat = row
        .evidence
        .iter()
        .find_map(|e| e.summary.strip_prefix("permission:stat:"))?;
    let mut parts = stat.split(':');
    let (kind, uid, gid, mode) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let gid: u32 = gid.parse().ok()?;
    let first = row.paths.first()?;
    let (root, rel) = first.split_once(':').unwrap_or((first.as_str(), ""));
    let (_, base) = root_paths.iter().find(|(id, _)| id == root)?;
    let path = if rel.is_empty() {
        base.clone()
    } else {
        format!("{base}/{rel}")
    };
    let dir = kind == "dir";
    let (euid, egid) = expected_owner;
    // Same group: adding the group bits is enough; otherwise the entry changes owner.
    let command = if gid == egid {
        format!(
            "chmod g+{} {}",
            if dir { "wx" } else { "rw" },
            sh_quote(&path)
        )
    } else {
        format!("chown {euid}:{egid} {}", sh_quote(&path))
    };
    let identity = format!("{euid}:{egid}");
    Some(HostFix {
        owner: format!("{uid}:{gid}"),
        mode: mode.to_string(),
        need: tr.fmt(
            if dir {
                "issues.fix.need_dir"
            } else {
                "issues.fix.need_file"
            },
            &[("owner", &identity)],
        ),
        command,
    })
}

/// One evidence card, translated.
#[derive(Debug, Clone)]
pub struct EvidenceLine {
    pub kind: String,
    pub text: String,
    /// Technical detail (inode numbers, service ids, raw codes), shown apart and muted.
    pub detail: String,
    pub current: bool,
    pub observed_at_iso: String,
    pub provenance: String,
}

/// Why no action can be planned: the category has none, or a blocker holds every item.
fn plan_note(category: Option<IssueCategory>) -> &'static str {
    match category {
        Some(c) if !has_actions(c) => "issues.no_action_category",
        _ => "issues.all_blocked",
    }
}

/// One line of the annex tree: a directory or a file at `depth` below the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnexNode {
    pub depth: usize,
    pub name: String,
    pub dir: bool,
    /// Nested lists to close before this node (the template emits `</ul></li>` that many times).
    pub close_before: usize,
}

#[derive(Debug, Clone)]
pub struct PlannedRow {
    pub plan_id: String,
    pub plan_status: String,
    pub dry_run: bool,
    pub kind: String,
    pub state: String,
    pub attributable: String,
    pub added: String,
    pub torrents: usize,
}

/// Indented tree of `root:rel` annex paths below `dir` (`root:rel` of the folder). Directories
/// come before the files they hold; paths outside `dir` keep their full relative path.
pub(crate) fn annex_tree(dir: &str, annexes: &[String]) -> Vec<AnnexNode> {
    let prefix = format!("{dir}/");
    let mut rels: Vec<Vec<&str>> = annexes
        .iter()
        .map(|a| {
            let rel = a
                .strip_prefix(&prefix)
                .unwrap_or(a.split_once(':').map_or(a, |x| x.1));
            rel.split('/').filter(|c| !c.is_empty()).collect()
        })
        .collect();
    rels.sort();
    rels.dedup();
    let mut out: Vec<AnnexNode> = Vec::new();
    let mut shown: Vec<&str> = Vec::new();
    for parts in &rels {
        let Some((file, dirs)) = parts.split_last() else {
            continue;
        };
        let common = shown.iter().zip(dirs).take_while(|(a, b)| a == b).count();
        shown.truncate(common);
        for (i, d) in dirs.iter().enumerate().skip(common) {
            out.push(AnnexNode {
                depth: i,
                name: (*d).to_string(),
                dir: true,
                close_before: 0,
            });
            shown.push(d);
        }
        out.push(AnnexNode {
            depth: dirs.len(),
            name: (*file).to_string(),
            dir: false,
            close_before: 0,
        });
    }
    // Nesting: a directory opens a list; a node shallower than the open depth closes lists.
    let mut open = 0usize;
    for n in &mut out {
        n.close_before = open.saturating_sub(n.depth);
        open = n.depth + usize::from(n.dir);
    }
    out
}

/// Lists still open after the last node of [`annex_tree`].
pub(crate) fn annex_open(tree: &[AnnexNode]) -> usize {
    tree.last().map_or(0, |n| n.depth + usize::from(n.dir))
}

#[derive(Debug, Template)]
#[template(path = "pages/selection_summary.html")]
pub struct SummaryPage<'a> {
    pub ctx: &'a Ctx,
    pub v: &'a SummaryView,
}

#[derive(Debug, Template)]
#[template(path = "pages/issue_detail.html")]
pub struct DetailPage<'a> {
    pub ctx: &'a Ctx,
    pub v: &'a DetailView,
}

#[derive(Debug, Template)]
#[template(path = "fragments/issue_detail.html")]
pub struct DetailFragment<'a> {
    pub ctx: &'a Ctx,
    pub v: &'a DetailView,
}

#[derive(Debug, Clone)]
pub struct SummaryView {
    pub count: usize,
    pub size: String,
    pub unknown: usize,
    /// The read-only sentence shown in the selection bar.
    pub text: String,
}

#[derive(Debug, Template)]
#[template(path = "fragments/selection_summary.html")]
pub struct SummaryFragment<'a> {
    pub ctx: &'a Ctx,
    pub v: &'a SummaryView,
}

fn severity(s: Severity) -> &'static str {
    match s {
        Severity::Critical => "critical",
        Severity::Warning => "warning",
        Severity::Info => "info",
    }
}

/// Every issue action that applies to `category`, as form options; `recommended` (an action
/// value) is marked, never preselected.
pub(crate) fn actions_for(
    ctx: &Ctx,
    category: IssueCategory,
    recommended: Option<&str>,
) -> Vec<ActionOption> {
    ALL_ACTIONS
        .into_iter()
        .filter(|a| a.accepts(category))
        .map(|a| ActionOption {
            value: forms::action_value(a),
            label: ctx.tr.t(action_key(a)),
            recommended: recommended == Some(forms::action_value(a)),
        })
        .collect()
}

/// "Blocked: a, b +N" with the translated blocker labels (empty without blocker).
fn blocked_text(ctx: &Ctx, blockers: &[String]) -> String {
    if blockers.is_empty() {
        return String::new();
    }
    let mut labels: Vec<String> = Vec::new();
    for b in blockers {
        let l = ctx.coded("blocker", b);
        if !labels.contains(&l) {
            labels.push(l);
        }
    }
    let mut list = labels
        .iter()
        .take(2)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if labels.len() > 2 {
        list.push_str(&format!(" +{}", labels.len() - 2));
    }
    ctx.tr.fmt("issues.blocked_by", &[("list", &list)])
}

/// "Sonarr queue entry 12" from a queue subject (`q:sonarr:12`); empty for other subjects.
fn queue_entry(ctx: &Ctx, subject: &str) -> String {
    match subject.strip_prefix("q:").and_then(|r| r.split_once(':')) {
        Some((service, id)) => {
            let service = match service {
                "sonarr" => "Sonarr",
                "radarr" => "Radarr",
                other => other,
            };
            ctx.tr
                .fmt("issues.queue_entry", &[("service", service), ("id", id)])
        }
        None => String::new(),
    }
}

fn row_view(ctx: &Ctx, r: &IssueRowVm, now_ms: i64) -> RowView {
    let sev = severity(r.severity);
    let (level, icon, severity_key) = severity_look(sev);
    let queue = r.category == IssueCategory::ArrQueue;
    RowView {
        id: r.id.clone(),
        subject: r.subject.clone(),
        name: r.name.clone(),
        kind: r.unit_kind,
        category: r.category.as_str(),
        age_days: (now_ms.saturating_sub(r.age_basis) / DAY_MS).max(0),
        size: bytes(r.logical_bytes),
        size_bytes: r.logical_bytes,
        torrents: r.torrent_count,
        torrent_name: r
            .torrents
            .first()
            .map(|t| t.name.clone())
            .unwrap_or_default(),
        torrent_more: r.torrent_count.saturating_sub(1),
        severity: sev,
        blockers: r.blockers.len(),
        level,
        icon,
        severity_key,
        blocked_text: blocked_text(ctx, &r.blockers),
        incomplete: r.completeness.state != "complete",
        checked: false,
        advice: issue_advice(r.category, r.outcome, &r.blockers, &r.evidence),
        queue_entry: if queue {
            queue_entry(ctx, &r.subject)
        } else {
            String::new()
        },
        queue_status: if queue {
            r.evidence
                .iter()
                .find(|e| e.code == "note.arr_queue")
                .map(|e| ctx.evidence(e).0)
                .unwrap_or_default()
        } else {
            String::new()
        },
    }
}

fn page_url(base: &str, q: &ListQuery, page: u32, select_all: bool) -> String {
    let mut url = format!(
        "{base}?page={page}&per_page={}&sort={}&dir={}&kind={}&hide_recent={}",
        q.per_page,
        sort_str(q.sort),
        if q.desc { "desc" } else { "asc" },
        kind_str(q.kind),
        u8::from(q.hide_recent)
    );
    if let Some(d) = q.recent_days {
        url.push_str(&format!("&recent_days={d}"));
    }
    if q.severity != SeverityFilter::All {
        url.push_str(&format!("&severity={}", severity_str(q.severity)));
    }
    if let Some(s) = &q.q {
        url.push_str("&q=");
        url.push_str(&url_encode(s));
    }
    if select_all {
        url.push_str("&select_all=1");
    }
    url
}

fn severity_str(s: SeverityFilter) -> &'static str {
    match s {
        SeverityFilter::All => "all",
        SeverityFilter::Critical => "critical",
        SeverityFilter::Warning => "warning",
        SeverityFilter::Info => "info",
    }
}

fn sort_str(s: SortKey) -> &'static str {
    match s {
        SortKey::Severity => "severity",
        SortKey::Name => "name",
        SortKey::Size => "size",
        SortKey::Age => "age",
    }
}

fn kind_str(k: KindFilter) -> &'static str {
    match k {
        KindFilter::All => "all",
        KindFilter::Folder => "folder",
        KindFilter::File => "file",
    }
}

fn read_sort(s: SortKey) -> IssueSort {
    match s {
        SortKey::Severity => IssueSort::Severity,
        SortKey::Name => IssueSort::Name,
        SortKey::Size => IssueSort::Size,
        SortKey::Age => IssueSort::Age,
    }
}

/// The read-model query of one list page: every filter, the sort and the page window.
fn list_query(
    category: Option<IssueCategory>,
    q: &ListQuery,
    min_age_days: Option<u32>,
    limit: u64,
) -> IssueQuery {
    IssueQuery {
        category,
        offset: u64::from(q.page.saturating_sub(1)) * u64::from(q.per_page),
        limit,
        ignored: Some(category.is_none()),
        unit_kind: match q.kind {
            KindFilter::All => None,
            KindFilter::Folder => Some(IssueUnitKind::Folder),
            KindFilter::File => Some(IssueUnitKind::File),
        },
        severity: match q.severity {
            SeverityFilter::All => None,
            SeverityFilter::Critical => Some(Severity::Critical),
            SeverityFilter::Warning => Some(Severity::Warning),
            SeverityFilter::Info => Some(Severity::Info),
        },
        search: q.q.clone(),
        sort: read_sort(q.sort),
        descending: q.desc,
        min_age_days,
        ..IssueQuery::default()
    }
}

/// The issues with these ids (current or ignored), whatever their rank; unknown ids are absent.
async fn find_issues(s: &AppState, ids: &[IssueId]) -> Result<Vec<IssueRowVm>, WebError> {
    let mut found = Vec::with_capacity(ids.len());
    for chunk in ids.chunks(ID_CHUNK) {
        let listing = s
            .read
            .issues(&IssueQuery {
                ids: chunk.iter().map(|i| i.0.clone()).collect(),
                limit: ID_CHUNK as u64,
                ..IssueQuery::default()
            })
            .await?;
        found.extend(listing.rows);
    }
    Ok(found)
}

/// Display-only flag of the list routes: tick every row of the current page (server round
/// trip; the default render and every other navigation tick nothing).
#[derive(Debug, Default, serde::Deserialize)]
pub struct SelectAllRaw {
    pub select_all: Option<String>,
}

impl SelectAllRaw {
    fn validate(&self) -> Result<bool, WebError> {
        match self.select_all.as_deref().map(str::trim) {
            None | Some("" | "0") => Ok(false),
            Some("1") => Ok(true),
            Some(_) => Err(WebError::invalid("select_all", "use 0 or 1")),
        }
    }
}

fn build_list(
    ctx: &Ctx,
    s: &AppState,
    listing: &IssueListVm,
    hidden: usize,
    q: &ListQuery,
    category: Option<IssueCategory>,
    select_all: bool,
) -> ListView {
    let ignored_mode = category.is_none();
    let now = s.clock.now().as_millis();
    let days = q.recent_days.unwrap_or(s.settings.hide_recent_days);
    let mut rows: Vec<RowView> = listing.rows.iter().map(|r| row_view(ctx, r, now)).collect();
    // The page suggestion: the action most rows of this page are advised (ties: first seen).
    let mut tally: Vec<(&'static str, usize)> = Vec::new();
    for a in rows.iter().filter_map(|r| r.advice.action) {
        let v = forms::action_value(a);
        match tally.iter_mut().find(|(x, _)| *x == v) {
            Some((_, n)) => *n += 1,
            None => tally.push((v, 1)),
        }
    }
    let best = tally
        .iter()
        .fold(None::<(&'static str, usize)>, |b, &(v, n)| match b {
            Some((_, m)) if m >= n => b,
            _ => Some((v, n)),
        });
    let total = usize::try_from(listing.total_count).unwrap_or(usize::MAX);
    let total_bytes = listing.total_logical_bytes;
    let pages =
        u32::try_from(total.div_ceil(q.per_page.max(1) as usize).max(1)).unwrap_or(u32::MAX);
    let base = match category {
        Some(c) => format!("/issues/{}", c.as_str()),
        None => "/ignored".to_string(),
    };
    // Select all never spans pages: it ticks exactly the rows this page shows.
    let page_bytes = rows
        .iter()
        .fold(0u64, |a, r| a.saturating_add(r.size_bytes));
    let on_page = rows.len();
    if select_all {
        for r in &mut rows {
            r.checked = true;
        }
    }
    let filters_active = q.q.is_some()
        || q.kind != KindFilter::All
        || q.severity != SeverityFilter::All
        || hidden > 0;
    let empty_key = if on_page > 0 {
        None
    } else if listing.session_finished_at_iso.is_none() {
        Some("empty.no_scan")
    } else if filters_active {
        Some("empty.filtered")
    } else if ignored_mode {
        Some("empty.ignored")
    } else {
        Some("empty.category")
    };
    // Without an advised action: the most frequent advice of the page with its count, or
    // "varied" when no two rows share one (never the first row's advice for the whole page).
    let mut shared: Vec<(Advice, usize)> = Vec::new();
    for r in &rows {
        match shared
            .iter_mut()
            .find(|(a, _)| a.label == r.advice.label && a.why == r.advice.why)
        {
            Some((_, n)) => *n += 1,
            None => shared.push((r.advice.clone(), 1)),
        }
    }
    let common = shared
        .into_iter()
        .fold(None::<(Advice, usize)>, |b, (a, n)| match b {
            Some((_, m)) if m >= n => b,
            _ => Some((a, n)),
        });
    let page_varied = on_page > 1 && common.as_ref().is_some_and(|(_, n)| *n == 1);
    let page_fallback_count = common.as_ref().map_or(0, |(_, n)| *n);
    let page_fallback = common.filter(|_| !page_varied).map(|(a, _)| a);
    let page_advice_manual = rows.iter().any(|r| {
        r.advice.manual && r.advice.action.map(forms::action_value) == best.map(|(v, _)| v)
    });
    let all_blocked = on_page > 0 && rows.iter().all(|r| r.advice.blocked);
    let can_plan = category.is_some_and(has_actions) && !all_blocked;
    let size = bytes(total_bytes);
    let sel_text = if select_all {
        ctx.tr.fmt(
            "issues.select_all_banner",
            &[("n", &on_page.to_string()), ("size", &bytes(page_bytes))],
        )
    } else {
        ctx.tr.t("issues.sel_none").to_string()
    };
    ListView {
        category: category.map(IssueCategory::as_str),
        title: category.map_or(ctx.tr.t("nav.ignored"), |c| ctx.tr.t(category_key(c))),
        rows,
        total_count: total,
        total_size: size.clone(),
        page: q.page,
        pages,
        q: q.q.clone().unwrap_or_default(),
        sort: sort_str(q.sort),
        dir: if q.desc { "desc" } else { "asc" },
        kind: kind_str(q.kind),
        hide_recent: q.hide_recent,
        hide_recent_days: days,
        base: base.clone(),
        page_advice: best.map(|(v, _)| v),
        page_advice_count: best.map_or(0, |(_, n)| n),
        page_fallback,
        snapshot_at: listing.session_finished_at_iso.clone(),
        actions: category
            .map(|c| actions_for(ctx, c, best.map(|(v, _)| v)))
            .unwrap_or_default(),
        prev_url: (q.page > 1).then(|| page_url(&base, q, q.page - 1, false)),
        next_url: (q.page < pages).then(|| page_url(&base, q, q.page + 1, false)),
        ignored_mode,
        per_page: q.per_page,
        select_all,
        select_all_url: page_url(&base, q, q.page, true),
        clear_url: page_url(&base, q, q.page, false),
        strip: ctx.tr.fmt(
            "issues.strip",
            &[
                ("n", &on_page.to_string()),
                ("m", &total.to_string()),
                ("size", &size),
            ],
        ),
        sel_text,
        hidden_note: (hidden > 0).then(|| {
            ctx.tn("issues.hidden_recent", hidden)
                .replace("{m}", &days.to_string())
        }),
        empty_key,
        on_page,
        filters_active,
        clear_filters_url: if ignored_mode {
            "/ignored".to_string()
        } else {
            format!("{base}?hide_recent=0")
        },
        severity: severity_str(q.severity),
        page_advice_manual,
        page_fallback_count,
        page_varied,
        can_plan,
        plan_note: plan_note(category),
        queue_note: category == Some(IssueCategory::ArrQueue),
    }
}

async fn list_response(
    ctx: &Ctx,
    s: &AppState,
    category: Option<IssueCategory>,
    q: &ListQuery,
    select_all: bool,
) -> Result<Response, WebError> {
    let days = q.recent_days.unwrap_or(s.settings.hide_recent_days);
    let min_age = (q.hide_recent && days > 0).then_some(days);
    let listing = s
        .read
        .issues(&list_query(category, q, min_age, u64::from(q.per_page)))
        .await?;
    // "Hidden as recent" is the exact difference with the same query without the age filter.
    let hidden = if min_age.is_some() {
        let all = s.read.issues(&list_query(category, q, None, 1)).await?;
        usize::try_from(all.total_count.saturating_sub(listing.total_count)).unwrap_or(0)
    } else {
        0
    };
    let view = build_list(ctx, s, &listing, hidden, q, category, select_all);
    Ok(render(
        ctx,
        &IssuesPage { ctx, v: &view },
        &IssuesFragment { ctx, v: &view },
    ))
}

/// `GET /issues/{category}`.
pub async fn list(
    ctx: Ctx,
    State(s): State<AppState>,
    path: Result<Path<String>, PathRejection>,
    query: Result<Query<ListQueryRaw>, QueryRejection>,
    all: Result<Query<SelectAllRaw>, QueryRejection>,
) -> Result<Response, WebError> {
    let Path(raw) = path.map_err(|_| WebError::not_found())?;
    let category = forms::category(&raw).map_err(|_| WebError::not_found())?;
    let Query(raw_q) = query.map_err(|_| WebError::invalid("query", "malformed query"))?;
    let q = raw_q.validate(s.settings.hide_recent_days > 0)?;
    let select_all = all
        .map_err(|_| WebError::invalid("query", "malformed query"))?
        .0
        .validate()?;
    list_response(&ctx, &s, Some(category), &q, select_all).await
}

/// `GET /ignored`.
pub async fn ignored(
    ctx: Ctx,
    State(s): State<AppState>,
    query: Result<Query<ListQueryRaw>, QueryRejection>,
    all: Result<Query<SelectAllRaw>, QueryRejection>,
) -> Result<Response, WebError> {
    let Query(raw_q) = query.map_err(|_| WebError::invalid("query", "malformed query"))?;
    let q = raw_q.validate(false)?;
    let select_all = all
        .map_err(|_| WebError::invalid("query", "malformed query"))?
        .0
        .validate()?;
    list_response(&ctx, &s, None, &q, select_all).await
}

/// `GET /issues/{category}/{issue_id}`.
pub async fn detail(
    ctx: Ctx,
    State(s): State<AppState>,
    path: Result<Path<(String, String)>, PathRejection>,
) -> Result<Response, WebError> {
    let Path((raw_cat, raw_id)) = path.map_err(|_| WebError::not_found())?;
    let category = forms::category(&raw_cat).map_err(|_| WebError::not_found())?;
    let id = forms::issue_id(&raw_id).map_err(|_| WebError::not_found())?;
    let row = s
        .read
        .issues(&IssueQuery {
            category: Some(category),
            ids: vec![id.0.clone()],
            limit: 1,
            include_detail: true,
            ..IssueQuery::default()
        })
        .await?
        .rows
        .into_iter()
        .next()
        .ok_or_else(WebError::not_found)?;
    let annex_nodes = row
        .paths
        .first()
        .map_or_else(Vec::new, |dir| annex_tree(dir, &row.annexes));
    let rv = row_view(&ctx, &row, s.clock.now().as_millis());
    let evidence = row
        .evidence
        .iter()
        .map(|e| {
            let (text, detail) = ctx.evidence(e);
            EvidenceLine {
                kind: ctx.coded("evidence", e.kind),
                text,
                detail,
                current: e.current,
                observed_at_iso: e.observed_at_iso.clone(),
                provenance: ctx.coded("provenance", e.provenance),
            }
        })
        .collect();
    let paths = row
        .paths
        .iter()
        .map(|p| (ctx.rooted(p), p.clone()))
        .collect();
    let view = DetailView {
        can_plan: has_actions(category) && !rv.advice.blocked,
        plan_note: if has_actions(category) {
            "issues.item_blocked"
        } else {
            "issues.no_action_category"
        },
        evidence,
        paths,
        actions: actions_for(&ctx, category, rv.advice.action.map(forms::action_value)),
        view: rv,
        category_label: ctx.tr.t(category_key(category)),
        outcome: format!("{:?}", row.outcome),
        first_seen: row.first_seen_at_iso.clone(),
        potential: bytes(row.potential_bytes),
        potential_counted: bytes(row.potential_counted_bytes),
        annex_tree: annex_nodes.clone(),
        annex_close_end: annex_open(&annex_nodes),
        planned: row
            .planned
            .iter()
            .map(|p| PlannedRow {
                plan_id: p.plan_id.clone(),
                plan_status: p.plan_status.clone(),
                dry_run: p.mode == "dry_run",
                kind: p.kind.clone(),
                state: p.state.clone(),
                attributable: bytes(p.expected_attributable),
                added: bytes(p.expected_added),
                torrents: p.torrents,
            })
            .collect(),
        fix: host_fix(
            &ctx.tr,
            &row,
            s.settings.expected_owner,
            &s.settings.root_paths,
        ),
        row,
    };
    Ok(render(
        &ctx,
        &DetailPage {
            ctx: &ctx,
            v: &view,
        },
        &DetailFragment {
            ctx: &ctx,
            v: &view,
        },
    ))
}

/// `POST /issues/selection-summary`: count and size of a selection. Read-only (a `POST` only
/// because selections can be large).
pub async fn selection_summary(
    Cmd(ctx): Cmd,
    State(s): State<AppState>,
    f: Result<Form<SelectionForm>, FormRejection>,
) -> Result<Response, WebError> {
    let ids: BTreeSet<IssueId> = forms::issue_ids(&parse_form(f)?.issue_ids)?
        .into_iter()
        .collect();
    let wanted: Vec<IssueId> = ids.iter().cloned().collect();
    let found = find_issues(&s, &wanted).await?;
    let size = bytes(
        found
            .iter()
            .fold(0u64, |a, r| a.saturating_add(r.logical_bytes)),
    );
    let unknown = ids.len() - found.len();
    let mut text = format!(
        "{} - {}: {}",
        ctx.tn("issues.sel_count", found.len()),
        ctx.tr.t("command.selection_total"),
        size
    );
    if unknown > 0 {
        text.push_str(" - ");
        text.push_str(&ctx.tn("issues.sel_unknown_count", unknown));
    }
    let view = SummaryView {
        count: found.len(),
        size,
        unknown,
        text,
    };
    Ok(render(
        &ctx,
        &SummaryPage {
            ctx: &ctx,
            v: &view,
        },
        &SummaryFragment {
            ctx: &ctx,
            v: &view,
        },
    ))
}

/// Subjects of an ignore or restore request: explicit `subjects`, or the subjects of the
/// selected `issue_ids` (all must be current issues; one unknown id rejects the request).
async fn resolve_subjects(s: &AppState, f: &IgnoreForm) -> Result<Vec<SubjectKey>, WebError> {
    if f.issue_ids.is_empty() {
        return forms::subjects(&f.subjects);
    }
    let ids: BTreeSet<IssueId> = forms::issue_ids(&f.issue_ids)?.into_iter().collect();
    let wanted: Vec<IssueId> = ids.iter().cloned().collect();
    let subjects: Vec<String> = find_issues(s, &wanted)
        .await?
        .into_iter()
        .map(|r| r.subject)
        .collect();
    if subjects.len() != ids.len() {
        return Err(WebError::from_class(
            &removarr_domain::error::ErrorClass::NotFound,
            Some("error.plan.selection_unknown"),
            "ignore selection names unknown issues",
        ));
    }
    forms::subjects(&subjects)
}

/// `POST /issues/ignore`: stored in the database with reason and date (never browser-only).
pub async fn ignore(
    Cmd(ctx): Cmd,
    State(s): State<AppState>,
    f: Result<Form<IgnoreForm>, FormRejection>,
) -> Result<Response, WebError> {
    let f = parse_form(f)?;
    let reason = forms::text(f.reason.as_deref(), "reason", MAX_REASON_CHARS)?;
    let subjects = resolve_subjects(&s, &f).await?;
    s.ignores
        .ignore(&subjects, reason.as_deref(), s.clock.now())
        .await?;
    Ok(see_other_flash(&ctx, "/ignored", "ignored"))
}

/// `POST /issues/restore`.
pub async fn restore(
    Cmd(ctx): Cmd,
    State(s): State<AppState>,
    f: Result<Form<IgnoreForm>, FormRejection>,
) -> Result<Response, WebError> {
    let f = parse_form(f)?;
    let subjects = resolve_subjects(&s, &f).await?;
    s.ignores.restore(&subjects).await?;
    Ok(see_other_flash(&ctx, "/ignored", "restored"))
}

/// `POST /issues/evaluate`: queues an `Evaluate` job (ARR and ffprobe reads only).
pub async fn evaluate(
    Cmd(ctx): Cmd,
    State(s): State<AppState>,
    f: Result<Form<SelectionForm>, FormRejection>,
) -> Result<Response, WebError> {
    let issue_ids = forms::issue_ids(&parse_form(f)?.issue_ids)?;
    let job = s.jobs.submit(JobKind::EvaluateIssues { issue_ids }).await?;
    Ok(see_other_flash(
        &ctx,
        &format!("/jobs/{}", job.id),
        "job_queued",
    ))
}

/// `POST /issues/verify-content`: queues a `VerifyContent` job (bounded full comparison).
pub async fn verify_content(
    Cmd(ctx): Cmd,
    State(s): State<AppState>,
    f: Result<Form<SelectionForm>, FormRejection>,
) -> Result<Response, WebError> {
    let issue_ids = forms::issue_ids(&parse_form(f)?.issue_ids)?;
    let job = s.jobs.submit(JobKind::VerifyContent { issue_ids }).await?;
    Ok(see_other_flash(
        &ctx,
        &format!("/jobs/{}", job.id),
        "job_queued",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn annexes_form_an_indented_tree_below_the_folder() {
        let t = annex_tree(
            "completed:Show",
            &paths(&[
                "completed:Show/Subs/en/a.srt",
                "completed:Show/info.nfo",
                "completed:Show/Subs/fr/b.srt",
                "completed:Show/Subs/en/a.srt",
            ]),
        );
        let flat: Vec<(usize, &str, bool, usize)> = t
            .iter()
            .map(|n| (n.depth, n.name.as_str(), n.dir, n.close_before))
            .collect();
        assert_eq!(
            flat,
            [
                (0, "Subs", true, 0),
                (1, "en", true, 0),
                (2, "a.srt", false, 0),
                (1, "fr", true, 1),
                (2, "b.srt", false, 0),
                (0, "info.nfo", false, 2),
            ]
        );
        assert_eq!(annex_open(&t), 0);
        assert!(annex_tree("completed:Show", &[]).is_empty());
        // a path outside the folder keeps its relative path, never the root prefix twice
        let t = annex_tree("completed:Show", &paths(&["completed:Other/x.nfo"]));
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].name, "Other");
    }
}
