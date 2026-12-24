//! Correlation of download hashes and media paths to ARR media identities, and queue item
//! classification. Pure functions over domain types (no I/O), so `issue-engine` can use the
//! same rules on stored data.
//!
//! Rules:
//! - several records naming the same media merge (their episode ids are united);
//! - records naming different media, or a mix of identified and unidentified records, are
//!   `Ambiguous` and never resolve to one media (fail-closed);
//! - for one content unit, the download records (hash) come first: library path candidates
//!   naming other media are ignored when one of them names the download's media
//!   (`Correlator::for_content`);
//! - a queue warning or error says nothing about hardlinks (INV-39): the queue classification
//!   below never feeds a hardlink verdict.

use std::collections::{BTreeMap, BTreeSet};

use crate::arr::{ArrHistoryRecord, ArrLibraryEntry, ArrMediaRef, ArrQueueItem, ArrService};
use crate::path::RootedPath;
use crate::torrent::{MappedPath, TorrentHash};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Correlation {
    /// ARR has no record for this hash or path.
    NotFound,
    /// Every record names this one media.
    Unique(ArrMediaRef),
    /// Records name several media, or mix identified and unidentified items.
    Ambiguous(Vec<ArrMediaRef>),
    /// ARR tracks the download but did not identify any media (unknown queue item).
    Unidentified,
}

impl Correlation {
    #[must_use]
    pub fn unique(&self) -> Option<&ArrMediaRef> {
        match self {
            Correlation::Unique(m) => Some(m),
            _ => None,
        }
    }
}

/// Index of the ARR records seen in one observation. Build it from `queue`, `history` and
/// `library` reads of every configured ARR service.
#[derive(Debug, Clone, Default)]
pub struct Correlator {
    by_hash: BTreeMap<TorrentHash, Vec<Option<ArrMediaRef>>>,
    by_path: BTreeMap<RootedPath, Vec<Option<ArrMediaRef>>>,
}

fn resolve(records: Option<&Vec<Option<ArrMediaRef>>>) -> Correlation {
    let Some(records) = records.filter(|r| !r.is_empty()) else {
        return Correlation::NotFound;
    };
    let unidentified = records.iter().any(Option::is_none);
    let mut merged: BTreeMap<(ArrService, i64), BTreeSet<i64>> = BTreeMap::new();
    for m in records.iter().flatten() {
        merged
            .entry((m.service, m.media_id))
            .or_default()
            .extend(m.episode_ids.iter().copied());
    }
    let refs: Vec<ArrMediaRef> = merged
        .into_iter()
        .map(|((service, media_id), eps)| ArrMediaRef {
            service,
            media_id,
            episode_ids: eps.into_iter().collect(),
        })
        .collect();
    match (refs.len(), unidentified) {
        (0, _) => Correlation::Unidentified,
        (1, false) => refs
            .into_iter()
            .next()
            .map_or(Correlation::NotFound, Correlation::Unique),
        _ => Correlation::Ambiguous(refs),
    }
}

impl Correlator {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_queue(&mut self, items: &[ArrQueueItem]) {
        for q in items {
            if let Some(h) = &q.download_id {
                self.by_hash
                    .entry(h.clone())
                    .or_default()
                    .push(q.media.clone());
            }
        }
    }

    pub fn add_history(&mut self, records: &[ArrHistoryRecord]) {
        for r in records {
            if let Some(h) = &r.download_id {
                self.by_hash
                    .entry(h.clone())
                    .or_default()
                    .push(r.media.clone());
            }
        }
    }

    /// Indexes ARR's current files by their mapped path. Unmapped paths are skipped (they
    /// cannot be compared with application paths).
    pub fn add_library(&mut self, entries: &[ArrLibraryEntry]) {
        for e in entries {
            if let MappedPath::Mapped { path, .. } = &e.file.path {
                self.by_path
                    .entry(path.clone())
                    .or_default()
                    .push(Some(e.media.clone()));
            }
        }
    }

    #[must_use]
    pub fn by_hash(&self, hash: &TorrentHash) -> Correlation {
        resolve(self.by_hash.get(hash))
    }

    /// Media whose ARR current file is exactly `path`.
    #[must_use]
    pub fn by_path(&self, path: &RootedPath) -> Correlation {
        resolve(self.by_path.get(path))
    }

    /// Records of `hashes` (queue and download history) and of `paths` (library files).
    fn records<'a>(
        &self,
        hashes: impl IntoIterator<Item = &'a TorrentHash>,
        paths: impl IntoIterator<Item = &'a RootedPath>,
    ) -> (Vec<Option<ArrMediaRef>>, Vec<Option<ArrMediaRef>>) {
        let mut by_hash: Vec<Option<ArrMediaRef>> = Vec::new();
        for h in hashes {
            by_hash.extend(self.by_hash.get(h).into_iter().flatten().cloned());
        }
        let mut by_path: Vec<Option<ArrMediaRef>> = Vec::new();
        for p in paths {
            by_path.extend(self.by_path.get(p).into_iter().flatten().cloned());
        }
        (by_hash, by_path)
    }

    /// One content unit: every hash of the torrents holding it, plus its candidate library
    /// paths. The download records (hashes) are the strongest evidence and resolve first:
    /// - hash records naming one media `m`: `Unique(m)` when there is no path record or at
    ///   least one path record names `m` (path records naming other media are weak name
    ///   candidates and are ignored); `Ambiguous` when path records exist and none names `m`;
    /// - hash records that are ambiguous or unidentified: that result;
    /// - no hash record: the path records alone must agree on one media.
    ///
    /// Hashes and paths ARR does not know are ignored.
    #[must_use]
    pub fn for_content<'a>(
        &self,
        hashes: impl IntoIterator<Item = &'a TorrentHash>,
        paths: impl IntoIterator<Item = &'a RootedPath>,
    ) -> Correlation {
        let (by_hash, by_path) = self.records(hashes, paths);
        match resolve(Some(&by_hash)) {
            Correlation::NotFound => resolve(Some(&by_path)),
            Correlation::Unique(m) => {
                let names_m = |r: &Option<ArrMediaRef>| {
                    r.as_ref()
                        .is_some_and(|r| r.service == m.service && r.media_id == m.media_id)
                };
                if by_path.is_empty() || by_path.iter().any(names_m) {
                    Correlation::Unique(m)
                } else {
                    let mut all = by_hash;
                    all.extend(by_path);
                    resolve(Some(&all))
                }
            }
            other => other,
        }
    }

    /// What the download records and the library candidates of one content unit name, for
    /// blocker details (e.g. `download -> radarr movie 1108; library candidates -> radarr
    /// movie 1109`).
    #[must_use]
    pub fn explain_content<'a>(
        &self,
        hashes: impl IntoIterator<Item = &'a TorrentHash>,
        paths: impl IntoIterator<Item = &'a RootedPath>,
    ) -> String {
        let (by_hash, by_path) = self.records(hashes, paths);
        format!(
            "download -> {}; library candidates -> {}",
            describe(&by_hash),
            describe(&by_path)
        )
    }
}

/// Distinct media named by `records`, sorted (`radarr movie 7`, `sonarr series 1`).
fn describe(records: &[Option<ArrMediaRef>]) -> String {
    if records.is_empty() {
        return "nothing".into();
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for r in records {
        seen.insert(match r {
            Some(m) => {
                let kind = match m.service {
                    ArrService::Sonarr => "series",
                    ArrService::Radarr => "movie",
                };
                format!("{} {kind} {}", m.service.as_str(), m.media_id)
            }
            None => "an unidentified item".into(),
        });
    }
    seen.into_iter().collect::<Vec<_>>().join(", ")
}

/// What a queue item says about an import by ARR (INV-16, blocker `ImportInProgress`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportActivity {
    /// `importPending` or `importing`: ARR is importing this media now.
    Active,
    /// `importBlocked`: ARR waits for a manual decision.
    Blocked,
    /// `downloading`, `imported`, `failedPending`, `failed`, `ignored`.
    Idle,
    /// A state this version does not know. Treated like `Active` by callers.
    Unknown,
}

#[must_use]
pub fn import_activity(item: &ArrQueueItem) -> ImportActivity {
    match item.tracked_state.as_str() {
        "importPending" | "importing" => ImportActivity::Active,
        "importBlocked" => ImportActivity::Blocked,
        "downloading" | "imported" | "failedPending" | "failed" | "ignored" => ImportActivity::Idle,
        _ => ImportActivity::Unknown,
    }
}

/// True when the item may be an import in progress (unknown states count, fail-closed).
#[must_use]
pub fn import_in_progress(item: &ArrQueueItem) -> bool {
    matches!(
        import_activity(item),
        ImportActivity::Active | ImportActivity::Unknown
    )
}

/// ARR's health flag for a queue item (`trackedDownloadStatus`). Informational only: a
/// warning or an error is never evidence that a hardlink is missing (INV-39).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueHealth {
    Ok,
    Warning,
    Error,
    Unknown,
}

#[must_use]
pub fn queue_health(item: &ArrQueueItem) -> QueueHealth {
    match item.status.as_str() {
        "ok" => QueueHealth::Ok,
        "warning" => QueueHealth::Warning,
        "error" => QueueHealth::Error,
        _ => QueueHealth::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(c: char) -> TorrentHash {
        TorrentHash::new(c.to_string().repeat(40)).unwrap()
    }

    fn sonarr(series: i64, eps: &[i64]) -> Option<ArrMediaRef> {
        Some(ArrMediaRef {
            service: ArrService::Sonarr,
            media_id: series,
            episode_ids: eps.to_vec(),
        })
    }

    fn queue(id: i64, hash: char, media: Option<ArrMediaRef>, state: &str) -> ArrQueueItem {
        ArrQueueItem {
            id,
            download_id: Some(h(hash)),
            media,
            status: "warning".into(),
            tracked_state: state.into(),
            messages: vec![],
        }
    }

    #[test]
    fn records_of_one_media_merge_episode_ids() {
        let mut c = Correlator::new();
        c.add_queue(&[
            queue(1, 'a', sonarr(1, &[103]), "importPending"),
            queue(2, 'a', sonarr(1, &[101]), "importPending"),
        ]);
        assert_eq!(
            c.by_hash(&h('a')),
            Correlation::Unique(sonarr(1, &[101, 103]).unwrap())
        );
        assert_eq!(c.by_hash(&h('f')), Correlation::NotFound);
    }

    #[test]
    fn different_media_or_unidentified_mix_is_ambiguous() {
        let mut c = Correlator::new();
        c.add_queue(&[
            queue(1, 'b', sonarr(1, &[102]), "downloading"),
            queue(2, 'b', sonarr(2, &[201]), "downloading"),
            queue(3, 'c', None, "importBlocked"),
            queue(4, 'd', sonarr(1, &[101]), "importBlocked"),
            queue(5, 'd', None, "importBlocked"),
        ]);
        assert!(matches!(c.by_hash(&h('b')), Correlation::Ambiguous(v) if v.len() == 2));
        assert_eq!(c.by_hash(&h('c')), Correlation::Unidentified);
        assert!(matches!(c.by_hash(&h('d')), Correlation::Ambiguous(v) if v.len() == 1));
        assert!(c.by_hash(&h('d')).unique().is_none());
    }

    #[test]
    fn queue_and_history_must_agree() {
        let mut c = Correlator::new();
        c.add_queue(&[queue(1, 'a', sonarr(1, &[101]), "importing")]);
        c.add_history(&[ArrHistoryRecord {
            download_id: Some(h('a')),
            media: sonarr(9, &[901]),
            event_type: "grabbed".into(),
            source_title: "x".into(),
            date: crate::time::Timestamp(0),
        }]);
        assert!(matches!(c.by_hash(&h('a')), Correlation::Ambiguous(_)));
    }

    fn radarr(movie: i64) -> ArrMediaRef {
        ArrMediaRef {
            service: ArrService::Radarr,
            media_id: movie,
            episode_ids: vec![],
        }
    }

    fn lib(name: &str) -> RootedPath {
        RootedPath::parse("media-0000000a", &format!("movies/{name}.mkv")).unwrap()
    }

    fn no_hash<'a>() -> [&'a TorrentHash; 0] {
        []
    }

    fn no_path<'a>() -> [&'a RootedPath; 0] {
        []
    }

    /// Hash 'a' -> movie 1108 (download history); library files: `right` (1108), `wrong`
    /// (1109); hash 'b' -> movies 1 and 2.
    fn content_correlator() -> Correlator {
        let mut c = Correlator::new();
        let history = |hash: char, movie: i64| ArrHistoryRecord {
            download_id: Some(h(hash)),
            media: Some(radarr(movie)),
            event_type: "grabbed".into(),
            source_title: "x".into(),
            date: crate::time::Timestamp(0),
        };
        c.add_history(&[history('a', 1108), history('b', 1), history('b', 2)]);
        c.by_path.insert(lib("right"), vec![Some(radarr(1108))]);
        c.by_path.insert(lib("wrong"), vec![Some(radarr(1109))]);
        c
    }

    #[test]
    fn content_trusts_the_download_over_weak_library_candidates() {
        let c = content_correlator();
        let (right, wrong) = (lib("right"), lib("wrong"));
        // hash{A} + paths{A, B}: the candidate naming another movie is ignored.
        assert_eq!(
            c.for_content([&h('a')], [&right, &wrong]),
            Correlation::Unique(radarr(1108))
        );
        assert_eq!(
            c.for_content([&h('a')], [&wrong, &right]),
            Correlation::Unique(radarr(1108))
        );
        // hash{A} alone.
        assert_eq!(
            c.for_content([&h('a')], no_path()),
            Correlation::Unique(radarr(1108))
        );
        // hash{A} + paths{B}: nothing confirms the download's movie.
        assert!(matches!(
            c.for_content([&h('a')], [&wrong]),
            Correlation::Ambiguous(v) if v.len() == 2
        ));
        // No hash record + paths{A, B}: the paths alone must agree.
        assert!(matches!(
            c.for_content([&h('f')], [&right, &wrong]),
            Correlation::Ambiguous(v) if v.len() == 2
        ));
        assert_eq!(
            c.for_content(no_hash(), [&wrong]),
            Correlation::Unique(radarr(1109))
        );
        // Ambiguous hash records stay ambiguous, whatever the paths say.
        assert!(matches!(
            c.for_content([&h('b')], [&right]),
            Correlation::Ambiguous(v) if v.len() == 2
        ));
        assert_eq!(c.for_content(no_hash(), no_path()), Correlation::NotFound);
    }

    #[test]
    fn content_explanation_names_both_sources() {
        let c = content_correlator();
        assert_eq!(
            c.explain_content([&h('a')], [&lib("wrong")]),
            "download -> radarr movie 1108; library candidates -> radarr movie 1109"
        );
        assert_eq!(
            c.explain_content([&h('f')], no_path()),
            "download -> nothing; library candidates -> nothing"
        );
    }

    #[test]
    fn import_activity_is_fail_closed() {
        let item = |s: &str| queue(1, 'a', None, s);
        assert_eq!(import_activity(&item("importing")), ImportActivity::Active);
        assert_eq!(
            import_activity(&item("importBlocked")),
            ImportActivity::Blocked
        );
        assert_eq!(import_activity(&item("imported")), ImportActivity::Idle);
        assert!(import_in_progress(&item("someFutureState")));
        assert!(import_in_progress(&item("importPending")));
        assert!(!import_in_progress(&item("downloading")));
        assert_eq!(queue_health(&item("x")), QueueHealth::Warning);
    }
}
