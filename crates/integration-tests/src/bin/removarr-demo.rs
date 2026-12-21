//! Demo environment (examples/demo): builds the synthetic parity tree in `<dir>/tree` and serves
//! fake qBittorrent, Radarr, Sonarr and Jellyfin APIs on fixed ports, so removarr can be tried
//! end to end without any real service. Test data only; never part of the release image.
//!
//! Usage: `removarr-demo [dir]` (default `/demo`). The tree is rebuilt at every start.

#![allow(clippy::expect_used, clippy::print_stdout)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use removarr_integration_tests::{now_secs, parity_torrents};
use removarr_testkit::fake_arr::{FakeArr, radarr_basic, sonarr_v10};
use removarr_testkit::fake_jellyfin::{FakeJellyfin, common_libraries, common_library};
use removarr_testkit::fake_qbit::FakeQbit;
use removarr_testkit::fixture::ParityFixture;

/// Makes every directory traversable again (the fixture leaves some unreadable on purpose),
/// so the previous tree can be removed.
fn unlock(dir: &Path) {
    let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o755));
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if fs::symlink_metadata(&p).is_ok_and(|m| m.is_dir()) {
                unlock(&p);
            }
        }
    }
}

#[tokio::main]
async fn main() {
    let dir = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "/demo".into()));
    let tree = dir.join("tree");
    let ready = dir.join("ready");
    let _ = fs::remove_file(&ready);
    if tree.exists() {
        unlock(&tree);
        fs::remove_dir_all(&tree).expect("remove the previous demo tree");
    }
    let fx = ParityFixture::build_at(&tree).expect("build the demo tree");

    let qbit = FakeQbit::spawn_at("v5.0.4", "0.0.0.0:8081").await;
    qbit.set_torrents(parity_torrents(now_secs()));
    let _radarr = FakeArr::start_at(radarr_basic(), "0.0.0.0:7878").await;
    let _sonarr = FakeArr::start_at(sonarr_v10(), "0.0.0.0:8989").await;
    let jellyfin = FakeJellyfin::start_at("0.0.0.0:8096").await;
    jellyfin.set_libraries(common_libraries());
    jellyfin.set_items(common_library());

    fs::write(&ready, "ok\n").expect("write the ready marker");
    println!(
        "removarr demo ready: tree {} (completed, incomplete, medias); fake qBittorrent :8081, \
         Radarr :7878, Sonarr :8989, Jellyfin :8096",
        fx.base().display()
    );
    // Runs until the container stops (compose uses `init: true` to forward SIGTERM).
    std::future::pending::<()>().await;
}
