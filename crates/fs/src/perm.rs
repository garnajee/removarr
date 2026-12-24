//! Ownership and permission anomaly detection. Pure: it reads signatures already in the
//! inventory and never touches the filesystem, never changes ownership or modes.
//!
//! Heuristic limits (documented for the issue engine): classic owner/group/other mode bits are
//! evaluated for the expected identity. Supplementary groups, POSIX ACLs, immutable flags and
//! read-only mounts are invisible to `stat`, so the verdict is "cannot be proven writable".
//! An owner other than the expected identity is reported only when it costs access: a file the
//! identity cannot read and write, a directory with content it cannot modify.

use std::collections::BTreeSet;

use removarr_domain::fs::{
    EntryKind, EntrySignature, PermissionFinding, PermissionKind, RootInventory,
};
use removarr_domain::path::{RelPath, RootedPath};

/// True when `(uid, gid)` can create, rename and unlink entries in a directory with this
/// signature (write and search permission), using the first matching permission class.
#[must_use]
pub fn can_modify_dir(sig: &EntrySignature, uid: u32, gid: u32) -> bool {
    if uid == 0 {
        return true;
    }
    let class_bits = if sig.uid == uid {
        (sig.mode >> 6) & 0o7
    } else if sig.gid == gid {
        (sig.mode >> 3) & 0o7
    } else {
        sig.mode & 0o7
    };
    class_bits & 0o3 == 0o3
}

/// True when `(uid, gid)` can read and write a file with this signature (first matching
/// permission class, as [`can_modify_dir`]). The owner of a file is irrelevant to removarr
/// otherwise: a root-owned `0666` file is as usable as one it owns.
#[must_use]
pub fn can_rw_file(sig: &EntrySignature, uid: u32, gid: u32) -> bool {
    if uid == 0 {
        return true;
    }
    let class_bits = if sig.uid == uid {
        (sig.mode >> 6) & 0o7
    } else if sig.gid == gid {
        (sig.mode >> 3) & 0o7
    } else {
        sig.mode & 0o7
    };
    class_bits & 0o6 == 0o6
}

#[must_use]
pub fn findings(inv: &RootInventory, owner: (u32, u32)) -> Vec<PermissionFinding> {
    let (uid, gid) = owner;
    let mut out = Vec::new();

    // Directories (with the root as ""), and the set of those that contain something.
    let mut parents_with_children: BTreeSet<RelPath> = BTreeSet::new();
    for e in &inv.entries {
        if let Some(p) = e.path.rel.parent() {
            parents_with_children.insert(p);
        }
    }

    if let Some(root_sig) = &inv.root_sig {
        let root_path = RootedPath::new(inv.root.clone(), RelPath::root());
        push_dir_findings(
            &mut out,
            root_path,
            root_sig,
            uid,
            gid,
            parents_with_children.contains(&RelPath::root()),
        );
    }
    for e in &inv.entries {
        match e.sig.kind {
            EntryKind::Dir => push_dir_findings(
                &mut out,
                e.path.clone(),
                &e.sig,
                uid,
                gid,
                parents_with_children.contains(&e.path.rel),
            ),
            EntryKind::File => {
                // Ownership matters only through access: a file another identity owns is a
                // finding only when the expected identity cannot read and write it.
                if e.sig.uid == uid {
                    if e.sig.mode & 0o200 == 0 {
                        out.push(PermissionFinding {
                            path: e.path.clone(),
                            kind: PermissionKind::NotWritableByOwner,
                        });
                    }
                } else if !can_rw_file(&e.sig, uid, gid) {
                    out.push(PermissionFinding {
                        path: e.path.clone(),
                        kind: PermissionKind::OwnerMismatch {
                            uid: e.sig.uid,
                            gid: e.sig.gid,
                        },
                    });
                }
            }
            // Symlink ownership is irrelevant to unlink and rename; other kinds are never acted on.
            EntryKind::Symlink | EntryKind::Other => {}
        }
    }
    out
}

fn push_dir_findings(
    out: &mut Vec<PermissionFinding>,
    path: RootedPath,
    sig: &EntrySignature,
    uid: u32,
    gid: u32,
    has_children: bool,
) {
    // A directory matters only when something inside it must be created, renamed or unlinked.
    if !has_children || can_modify_dir(sig, uid, gid) {
        return;
    }
    if sig.uid != uid {
        out.push(PermissionFinding {
            path: path.clone(),
            kind: PermissionKind::OwnerMismatch {
                uid: sig.uid,
                gid: sig.gid,
            },
        });
    }
    out.push(PermissionFinding {
        path,
        kind: PermissionKind::ParentNotWritable,
    });
}
