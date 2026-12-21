//! `youtube-corpus triage select` against a real Postgres (#193): cached views keyed by content
//! and producer revision, the reprocessing path, stored SponsorBlock masks, untouched originals.

use uuid::Uuid;
use youtube_corpus::transcript_triage::{Deprioritization, SelectOptions, TriageConfig};
use youtube_corpus::transcript_triage_store::{select_from_corpus, TriageSelectRequest};

#[tokio::test]
#[ignore = "requires DATABASE_URL and a pgvector-enabled Postgres database"]
async fn triage_select_caches_views_and_recomputes_on_reprocessing() {
    let Ok(database_url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL unset; skipping");
        return;
    };
    let pool = youtube_corpus::db::connect(&database_url).await.unwrap();
    youtube_corpus::db::migrate(&pool).await.unwrap();

    let channel = format!("tr-{}", Uuid::new_v4().simple());
    let intro = "welcome back to the channel and do not forget to subscribe today";
    let mut videos = Vec::new();
    let mut streams = Vec::new();
    for (position, texts) in [
        vec![
            intro,
            "tariffs are paid by domestic importers not by foreign countries",
        ],
        vec![
            intro,
            "this video is sponsored by a vpn company use my code",
            "No.",
        ],
    ]
    .into_iter()
    .enumerate()
    {
        let video_id = Uuid::new_v4();
        let youtube_id = format!("tr{}", &video_id.simple().to_string()[..9]);
        sqlx::query(
            "INSERT INTO videos (id, youtube_id, source_url, title, channel_id, upload_date)
             VALUES ($1, $2, $3, 'Triage fixture', $4, $5)",
        )
        .bind(video_id)
        .bind(&youtube_id)
        .bind(format!("https://www.youtube.com/watch?v={youtube_id}"))
        .bind(&channel)
        .bind(format!("2026010{}", position + 1))
        .execute(&pool)
        .await
        .unwrap();
        let stream_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO transcript_streams (id, video_id, source_kind, language, status)
             VALUES ($1, $2, 'caption_manual', 'en', 'completed')",
        )
        .bind(stream_id)
        .bind(video_id)
        .execute(&pool)
        .await
        .unwrap();
        for (index, text) in texts.iter().enumerate() {
            sqlx::query(
                "INSERT INTO transcript_segments
                 (id, stream_id, video_id, segment_index, start_seconds, end_seconds, text, language)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, 'en')",
            )
            .bind(Uuid::new_v4())
            .bind(stream_id)
            .bind(video_id)
            .bind(index as i64)
            .bind(index as f64 * 10.0)
            .bind(index as f64 * 10.0 + 10.0)
            .bind(*text)
            .execute(&pool)
            .await
            .unwrap();
        }
        videos.push((video_id, youtube_id));
        streams.push(stream_id);
    }
    // A stored SponsorBlock snapshot masks the sponsor read of the second video.
    let snapshot = youtube_corpus::parse_hash_response(
        &videos[1].1,
        &["sponsor".to_string()],
        &serde_json::json!([{
            "videoID": videos[1].1,
            "segments": [{"category": "sponsor", "actionType": "skip", "segment": [10.0, 20.0], "UUID": "s"}]
        }])
        .to_string()
        .into_bytes(),
    )
    .unwrap();
    youtube_corpus::persist_sponsorblock_snapshot(&pool, videos[1].0, &snapshot)
        .await
        .unwrap();

    let request = |query: &str, recompute: bool, include_deprioritized: bool| TriageSelectRequest {
        query: query.to_string(),
        video_ids: Some(videos.iter().map(|(id, _)| *id).collect()),
        corpus_id: None,
        config: TriageConfig::default(),
        select: SelectOptions {
            limit: 10,
            include_deprioritized,
            boost_argument_signals: false,
        },
        recompute,
    };

    let first = select_from_corpus(&pool, &request("tariffs importers", false, false))
        .await
        .unwrap();
    assert_eq!(first.streams, 2);
    assert_eq!(first.streams_recomputed, 2);
    assert_eq!(first.segments, 5);
    // The repeated intro and the masked sponsor read are deprioritized; "No." stays.
    assert_eq!(first.candidates, 3);
    assert_eq!(first.masked_videos, 1);
    assert_eq!(
        first.passages[0].original_text,
        "tariffs are paid by domestic importers not by foreign countries"
    );

    let cached = select_from_corpus(&pool, &request("subscribe", false, true))
        .await
        .unwrap();
    assert_eq!(cached.streams_recomputed, 0);
    assert_eq!(cached.passages.len(), 2);
    assert!(cached.passages.iter().any(|passage| matches!(
        passage.deprioritized.first(),
        Some(Deprioritization::Repeat { exact: true, .. })
    )));

    // A reprocessed stream (new processing revision) is rebuilt; --recompute rebuilds all.
    sqlx::query("UPDATE transcript_streams SET processing_config = '{\"stage\":\"segments\"}' WHERE id = $1")
        .bind(streams[0])
        .execute(&pool)
        .await
        .unwrap();
    let reprocessed = select_from_corpus(&pool, &request("tariffs", false, false))
        .await
        .unwrap();
    assert_eq!(reprocessed.streams_recomputed, 1);
    let forced = select_from_corpus(&pool, &request("tariffs", true, false))
        .await
        .unwrap();
    assert_eq!(forced.streams_recomputed, 2);

    // Originals are untouched.
    let originals: Vec<String> = sqlx::query_scalar(
        "SELECT text FROM transcript_segments WHERE stream_id = $1 ORDER BY segment_index",
    )
    .bind(streams[0])
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(originals[0], intro);

    for (video_id, _) in videos {
        sqlx::query("DELETE FROM videos WHERE id = $1")
            .bind(video_id)
            .execute(&pool)
            .await
            .unwrap();
    }
}
