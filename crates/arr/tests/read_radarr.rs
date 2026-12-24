#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;

use common::*;
use removarr_arr::correlate::{Correlation, Correlator};
use removarr_domain::arr::{ArrService, MediaKind};
use removarr_domain::ports::ArrRead;
use removarr_domain::torrent::TorrentHash;
use removarr_testkit::fake_arr::HASH_MOVIE;

#[tokio::test]
async fn library_lists_movies_with_files_only() {
    let c = radarr(&[]).await;
    let r = c.reader();
    assert_eq!(r.service(), ArrService::Radarr);
    let lib = r.library().await.unwrap();
    assert_eq!(lib.len(), 1);
    let m = &lib[0];
    assert_eq!(m.media, radarr_ref(7));
    assert_eq!(m.identity.kind, MediaKind::Movie);
    assert_eq!(m.identity.year, Some(2021));
    assert_eq!(m.identity.external_ids.get("imdb").unwrap(), "tt0000007");
    assert_eq!(m.file.file_id, 70);
    assert_eq!(m.file.size, 5_000_000);
    assert_eq!(m.file.path.as_rooted().unwrap().root, c.media_root());
    assert!(m.monitored);
}

#[tokio::test]
async fn queue_history_and_preview_for_a_movie() {
    let c = radarr(&[]).await;
    let r = c.reader();
    let q = r.queue().await.unwrap();
    let first = c
        .fake
        .recorded()
        .into_iter()
        .find(|x| x.path == "/api/v3/queue")
        .unwrap();
    assert_eq!(first.query.get("includeUnknownMovieItems").unwrap(), "true");
    let hash = TorrentHash::new(HASH_MOVIE).unwrap();
    let h = r.history_for_download(&hash).await.unwrap();
    let mut cor = Correlator::new();
    cor.add_queue(&q);
    cor.add_history(&h);
    assert_eq!(cor.by_hash(&hash), Correlation::Unique(radarr_ref(7)));

    let d = r
        .manual_import_preview(
            &completed("Synthetic.Movie.2021.1080p.BluRay-SYN"),
            Some(&radarr_ref(7)),
        )
        .await
        .unwrap();
    assert_eq!(d.len(), 1);
    assert!(d[0].approved, "{:?}", d[0].rejections);
    assert!(d[0].episode_ids.is_empty());
    // With a movieId, Radarr ignores `folder` and lists the movie's library folder instead:
    // the preview names only the folder, and the media is checked on each row.
    let preview = c
        .fake
        .recorded()
        .into_iter()
        .find(|x| x.path == "/api/v3/manualimport")
        .unwrap();
    assert!(
        preview
            .query
            .get("folder")
            .is_some_and(|f| f.ends_with("Synthetic.Movie.2021.1080p.BluRay-SYN")),
        "{:?}",
        preview.query
    );
    assert!(
        !preview.query.contains_key("movieId"),
        "{:?}",
        preview.query
    );
    assert_eq!(c.fake.mutating_count(), 0);
}

#[tokio::test]
async fn preview_row_of_another_movie_is_rejected_locally() {
    let c = radarr(&[]).await;
    let d = c
        .reader()
        .manual_import_preview(
            &completed("Synthetic.Movie.2021.1080p.BluRay-SYN"),
            Some(&radarr_ref(8)),
        )
        .await
        .unwrap();
    assert_eq!(d.len(), 1);
    assert!(!d[0].approved);
    assert_eq!(
        d[0].rejections,
        vec!["removarr: ARR identified a different media".to_string()]
    );
}
