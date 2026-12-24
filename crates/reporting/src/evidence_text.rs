//! Text of one evidence entry: a stable code with its parameters (translated by the web) and
//! an English text (exports). Internal ids and raw codes go to the `detail` parameter only.

use removarr_domain::evidence::{ContentProof, EvidenceKind, IdentityProof};
use removarr_domain::fs::PhysicalId;

use crate::timefmt::iso;

/// Every evidence text code ([`crate::EvidenceVm::code`]); the web has a translation for each.
pub const EVIDENCE_CODES: &[&str] = &[
    "physical",
    "same_physical.same",
    "same_physical.distinct",
    "content.none",
    "content.name_size",
    "content.semantic",
    "content.sampled",
    "content.identical",
    "content.differs",
    "identity.arr",
    "identity.arr_matched",
    "identity.name_parse",
    "identity.ambiguous",
    "identity.none",
    "quality",
    "torrent_holds",
    "service_unavailable",
    "note.no_torrent_holds_path",
    "note.no_inode_shared_with_completed",
    "note.no_inode_shared_with_media",
    "note.links_outside_scanned_trees_possible",
    "note.unmanaged_by_arr",
    "note.arr_identity_unknown",
    "note.symlink_not_followed",
    "note.junk_extension",
    "note.orphan_subtitle",
    "note.stored_candidates_no_longer_resolve",
    "note.arr_queue",
    "note.permission.stat",
    "note.permission.owner_mismatch",
    "note.permission.parent_not_writable",
    "note.permission.not_writable_by_owner",
    "note.inode_shared_with_torrent_file",
    "note.inode_also_in_media",
    "note.torrent_state",
    "note.file_absent",
    "note.mapping.no_rule",
    "note.mapping.invalid",
    "note.mapping.declared_external",
    "note.mapping.outside_roots",
    "note.mapping.other",
    "note.arr_preview.approved",
    "note.arr_preview.missing",
    "note.arr_preview.rejected_not_upgrade",
    "note.arr_preview.rejected_other",
    "note.probe.ok",
    "note.probe.failed",
    "note.verify",
    "note.other",
];

/// Parameters of an evidence text.
pub(crate) type Params = Vec<(&'static str, String)>;

/// `(kind, code, params, English text)` of an evidence entry.
pub(crate) fn describe(kind: &EvidenceKind) -> (&'static str, &'static str, Params, String) {
    let inode = |p: &PhysicalId| format!("{}:{}", p.dev, p.ino);
    match kind {
        EvidenceKind::Physical { path, sig } => (
            "physical",
            "physical",
            vec![
                ("path", path.to_string()),
                ("size", sig.size.to_string()),
                ("links", sig.nlink.to_string()),
            ],
            format!("{path} ({} bytes, link count {})", sig.size, sig.nlink),
        ),
        // Equal identities prove one physical file; different ones prove two distinct files.
        EvidenceKind::SamePhysical { a, b } if a == b => (
            "same_physical",
            "same_physical.same",
            vec![("detail", format!("inode {}", inode(a)))],
            format!("same physical file (inode {})", inode(a)),
        ),
        EvidenceKind::SamePhysical { a, b } => (
            "distinct_physical",
            "same_physical.distinct",
            vec![(
                "detail",
                format!("inode {} \u{2260} {}", inode(a), inode(b)),
            )],
            format!("distinct files: inode {} \u{2260} {}", inode(a), inode(b)),
        ),
        EvidenceKind::Content { a, b, proof } => {
            let (code, text, extra) = content_text(proof);
            let mut params = vec![("a", a.to_string()), ("b", b.to_string())];
            params.extend(extra);
            ("content", code, params, format!("{a} vs {b}: {text}"))
        }
        EvidenceKind::Identity { subject, proof } => match subject.strip_prefix("note:") {
            Some(note) if matches!(proof, IdentityProof::None) => {
                let (code, params, en) = note_text(note);
                ("note", code, params, en)
            }
            _ => {
                let (code, params, en) = identity_text(subject, proof);
                ("identity", code, params, en)
            }
        },
        EvidenceKind::Quality { subject, .. } => (
            "quality",
            "quality",
            vec![("detail", subject.clone())],
            format!("quality recorded by Sonarr/Radarr ({subject})"),
        ),
        EvidenceKind::TorrentHolds {
            hash,
            state,
            progress,
            path,
        } => {
            let pct = format!("{:.0}", progress * 100.0);
            let short = hash.as_str().get(..8).unwrap_or(hash.as_str());
            (
                "torrent_holds",
                "torrent_holds",
                vec![
                    ("path", path.to_string()),
                    ("torrent_state", state.as_str().to_string()),
                    ("progress", pct.clone()),
                    ("detail", format!("torrent {short}")),
                ],
                format!(
                    "torrent {} uses {path} ({}, {pct}%)",
                    hash.as_str(),
                    state.as_str()
                ),
            )
        }
        EvidenceKind::ServiceUnavailable { service, reason } => (
            "service_unavailable",
            "service_unavailable",
            vec![
                ("service", service.as_str().to_string()),
                ("detail", reason.clone()),
            ],
            format!("{} unavailable: {reason}", service.as_str()),
        ),
    }
}

fn content_text(proof: &ContentProof) -> (&'static str, String, Params) {
    match proof {
        ContentProof::None => ("content.none", "content not compared".into(), vec![]),
        ContentProof::NameSize => (
            "content.name_size",
            "same name and size only, content not compared".into(),
            vec![],
        ),
        ContentProof::Semantic { score_milli } => (
            "content.semantic",
            format!("similar media (score {score_milli}/1000)"),
            vec![("score", (score_milli / 10).to_string())],
        ),
        ContentProof::Sampled => (
            "content.sampled",
            "sampled parts compared only".into(),
            vec![],
        ),
        ContentProof::Identical { compared_at } => {
            let at = iso(compared_at.as_millis());
            (
                "content.identical",
                format!("identical (full compare at {at})"),
                vec![("at", at)],
            )
        }
        ContentProof::Differs { offset } => (
            "content.differs",
            format!("differs at byte {offset}"),
            vec![("offset", offset.to_string())],
        ),
    }
}

/// A note the web does not know: shown as a generic note, its code as the technical detail.
fn other_note(note: &str) -> (&'static str, Params, String) {
    (
        "note.other",
        vec![("detail", note.to_string())],
        note.to_string(),
    )
}

/// Code, parameters and English text of a `note:` entry (the `note:` prefix removed).
fn note_text(note: &str) -> (&'static str, Params, String) {
    let (head, rest) = note.split_once(':').unwrap_or((note, ""));
    let simple = |code: &'static str, en: &str| (code, Vec::new(), en.to_string());
    match head {
        "no_torrent_holds_path" => {
            simple("note.no_torrent_holds_path", "no torrent uses this path")
        }
        "no_inode_shared_with_completed" => simple(
            "note.no_inode_shared_with_completed",
            "no file under the completed root is the same physical file",
        ),
        "no_inode_shared_with_media" => simple(
            "note.no_inode_shared_with_media",
            "no media file is the same physical file",
        ),
        "links_outside_scanned_trees_possible" => simple(
            "note.links_outside_scanned_trees_possible",
            "the file has more names on disk than were seen: one may exist outside the scanned folders",
        ),
        "unmanaged_by_arr" => simple(
            "note.unmanaged_by_arr",
            "Sonarr/Radarr do not manage this file",
        ),
        "arr_identity_unknown" => simple(
            "note.arr_identity_unknown",
            "Sonarr/Radarr could not tell which media this is",
        ),
        "symlink_not_followed" => {
            simple("note.symlink_not_followed", "symbolic link, never followed")
        }
        "junk_extension" => simple("note.junk_extension", "unwanted file extension"),
        "orphan_subtitle" => simple("note.orphan_subtitle", "subtitle without a matching video"),
        "stored_candidates_no_longer_resolve" => simple(
            "note.stored_candidates_no_longer_resolve",
            "some stored candidates no longer match current files",
        ),
        "arr_queue" => match rest
            .strip_prefix("status:")
            .and_then(|r| r.split_once(":state:"))
        {
            Some((status, state)) => (
                "note.arr_queue",
                vec![
                    ("arr_status", status.to_string()),
                    ("arr_state", state.to_string()),
                ],
                format!("Sonarr/Radarr queue: status {status}, import state {state}"),
            ),
            None => other_note(note),
        },
        "permission" => {
            let (kind, detail) = rest.split_once(':').unwrap_or((rest, ""));
            // Owner and mode as scanned: the English text stays the raw note, which the item
            // page parses to build the server-side fix.
            if kind == "stat" {
                return (
                    "note.permission.stat",
                    vec![("detail", detail.to_string())],
                    note.to_string(),
                );
            }
            let code = match kind {
                "owner_mismatch" => "note.permission.owner_mismatch",
                "parent_not_writable" => "note.permission.parent_not_writable",
                "not_writable_by_owner" => "note.permission.not_writable_by_owner",
                _ => return other_note(note),
            };
            (
                code,
                vec![("detail", detail.to_string())],
                format!("permission: {kind} {detail}")
                    .trim_end()
                    .to_string(),
            )
        }
        "inode_shared_with_torrent_file" => (
            "note.inode_shared_with_torrent_file",
            vec![("path", rest.to_string())],
            format!("same physical file as the torrent file {rest}"),
        ),
        "inode_also_in_media" => (
            "note.inode_also_in_media",
            vec![("path", rest.to_string())],
            format!("{rest} is also in the media library (same physical file)"),
        ),
        "torrent_state" => (
            "note.torrent_state",
            vec![("torrent_state", rest.to_string())],
            format!("torrent state {rest}"),
        ),
        "file_absent" => (
            "note.file_absent",
            vec![("path", rest.to_string())],
            format!("file absent from disk: {rest}"),
        ),
        "mapping" => {
            let (field, fault) = rest.split_once(':').unwrap_or((rest, ""));
            let (code, detail) = match fault {
                "no_rule" => ("note.mapping.no_rule", ""),
                "invalid" => ("note.mapping.invalid", ""),
                "declared_external" => ("note.mapping.declared_external", ""),
                "outside_roots" => ("note.mapping.outside_roots", ""),
                other => ("note.mapping.other", other),
            };
            (
                code,
                vec![("field", field.to_string()), ("detail", detail.to_string())],
                format!("{field}: {fault}"),
            )
        }
        "arr_preview" => {
            let verdicts = [
                ("approved:", "note.arr_preview.approved"),
                ("missing:", "note.arr_preview.missing"),
                (
                    "rejected:not_upgrade:",
                    "note.arr_preview.rejected_not_upgrade",
                ),
                ("rejected:other:", "note.arr_preview.rejected_other"),
            ];
            match verdicts
                .iter()
                .find_map(|(p, c)| rest.strip_prefix(p).map(|path| (*c, path)))
            {
                Some((code, path)) => (
                    code,
                    vec![("path", path.to_string())],
                    format!("Sonarr/Radarr import preview: {rest}"),
                ),
                None => other_note(note),
            }
        }
        "probe" => {
            if let Some(path) = rest.strip_prefix("ok:") {
                (
                    "note.probe.ok",
                    vec![("path", path.to_string())],
                    format!("ffprobe read {path}"),
                )
            } else if let Some(r) = rest.strip_prefix("failed:") {
                let (class, path) = r.split_once(':').unwrap_or((r, ""));
                (
                    "note.probe.failed",
                    vec![("path", path.to_string()), ("detail", class.to_string())],
                    format!("ffprobe failed on {path} ({class})"),
                )
            } else {
                other_note(note)
            }
        }
        "verify" => (
            "note.verify",
            vec![("detail", rest.to_string())],
            format!("content check refused ({rest})"),
        ),
        _ => other_note(note),
    }
}

/// `radarr` as `Radarr` (service names are proper names).
fn service_name(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// Code, parameters and English text of an identity entry. A Sonarr/Radarr media id is a
/// technical detail, never the subject.
fn identity_text(subject: &str, proof: &IdentityProof) -> (&'static str, Params, String) {
    let (who, detail) = match subject.split_once(':') {
        Some(("arr", rest)) => {
            let (svc, id) = rest.split_once(':').unwrap_or((rest, ""));
            (service_name(svc), format!("{svc} #{id}"))
        }
        Some(("pair", path)) => (path.to_string(), String::new()),
        _ => (subject.to_string(), String::new()),
    };
    let (code, en, score) = match proof {
        IdentityProof::ArrMatched if subject.starts_with("arr:") => (
            "identity.arr",
            format!("identified by {who} ({detail})"),
            String::new(),
        ),
        IdentityProof::ArrMatched => (
            "identity.arr_matched",
            format!("same media as {who}, confirmed by Sonarr/Radarr"),
            String::new(),
        ),
        IdentityProof::NameParse { score_milli } => (
            "identity.name_parse",
            format!(
                "probably the same media as {who} (name match, confidence {}%)",
                score_milli / 10
            ),
            (score_milli / 10).to_string(),
        ),
        IdentityProof::Ambiguous => (
            "identity.ambiguous",
            format!("several possible media for {who}: decide manually"),
            String::new(),
        ),
        IdentityProof::None => (
            "identity.none",
            format!("no identity proof for {who}"),
            String::new(),
        ),
    };
    (
        code,
        vec![("subject", who), ("score", score), ("detail", detail)],
        en,
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn note(code: &str) -> EvidenceKind {
        EvidenceKind::Identity {
            subject: format!("note:{code}"),
            proof: IdentityProof::None,
        }
    }

    #[test]
    fn distinct_inodes_are_never_called_the_same_file() {
        let a = PhysicalId {
            dev: 2_097_188,
            ino: 68_499,
        };
        let b = PhysicalId {
            dev: 2_097_188,
            ino: 77_132,
        };
        let (kind, code, params, en) = describe(&EvidenceKind::SamePhysical { a, b });
        assert_eq!(
            (kind, code),
            ("distinct_physical", "same_physical.distinct")
        );
        assert!(en.contains("distinct") && en.contains('\u{2260}') && !en.contains('='));
        assert!(
            params
                .iter()
                .any(|(k, v)| *k == "detail" && v.contains("68499"))
        );
        let (kind, code, _, en) = describe(&EvidenceKind::SamePhysical { a, b: a });
        assert_eq!((kind, code), ("same_physical", "same_physical.same"));
        assert!(en.contains("same physical file"));
    }

    #[test]
    fn every_code_is_listed_and_no_debug_text_leaks() {
        let kinds = [
            note("no_torrent_holds_path"),
            note("junk_extension"),
            note("mapping:save_path:outside_roots"),
            note("mapping:file:brand_new"),
            note("arr_queue:status:warning:state:importBlocked"),
            note("arr_preview:rejected:not_upgrade:media-aabbccdd:Movies/a.mkv"),
            note("probe:failed:Io:completed:a.mkv"),
            note("permission:owner_mismatch:0:0"),
            note("verify:too_large"),
            note("something_new:x"),
            EvidenceKind::Identity {
                subject: "arr:radarr:427".into(),
                proof: IdentityProof::ArrMatched,
            },
            EvidenceKind::Identity {
                subject: "pair:completed:a.mkv".into(),
                proof: IdentityProof::NameParse { score_milli: 916 },
            },
        ];
        for k in &kinds {
            let (_, code, params, en) = describe(k);
            assert!(EVIDENCE_CODES.contains(&code), "{code}");
            assert!(
                !en.contains("NameParse") && !en.contains("ArrMatched"),
                "{en}"
            );
            for (_, v) in &params {
                assert!(!v.contains("NameParse {"), "{v}");
            }
        }
        let (_, code, params, _) = describe(&kinds[4]);
        assert_eq!(code, "note.arr_queue");
        assert!(params.contains(&("arr_state", "importBlocked".to_string())));
        let (_, code, params, _) = describe(&kinds[10]);
        assert_eq!(code, "identity.arr");
        assert!(params.contains(&("subject", "Radarr".to_string())));
        assert!(params.contains(&("detail", "radarr #427".to_string())));
        let (_, code, params, _) = describe(&kinds[11]);
        assert_eq!(code, "identity.name_parse");
        assert!(params.contains(&("score", "91".to_string())));
        assert_eq!(describe(&kinds[9]).1, "note.other");
        // the item page parses the raw owner and mode note from the English text
        let (_, code, _, en) = describe(&note("permission:stat:dir:1026:100:0755"));
        assert_eq!(code, "note.permission.stat");
        assert_eq!(en, "permission:stat:dir:1026:100:0755");
        assert_eq!(describe(&kinds[3]).1, "note.mapping.other");
    }
}
