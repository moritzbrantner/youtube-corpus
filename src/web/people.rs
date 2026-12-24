//! People of a corpus: face and voice matches, their names and where they occur.

use axum::extract::{Path as AxumPath, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use uuid::Uuid;

use super::context::WebContext;
use super::error::ApiError;
use crate::entities::PersonOccurrencesReport;

pub(super) fn router() -> Router<WebContext> {
    Router::new()
        .route(
            "/api/corpora/{corpus_id}/face-matches",
            get(get_face_matches),
        )
        .route(
            "/api/corpora/{corpus_id}/face-matches/run",
            post(run_face_matches),
        )
        .route(
            "/api/corpora/{corpus_id}/face-matches/corrections",
            post(correct_face_matches),
        )
        .route(
            "/api/corpora/{corpus_id}/voice-matches",
            get(get_voice_matches),
        )
        .route(
            "/api/corpora/{corpus_id}/voice-matches/run",
            post(run_voice_matches),
        )
        .route(
            "/api/corpora/{corpus_id}/voice-matches/corrections",
            post(correct_voice_matches),
        )
        .route(
            "/api/corpora/{corpus_id}/voice-matches/face-links",
            post(review_face_voice_link),
        )
        .route(
            "/api/corpora/{corpus_id}/person-names",
            get(get_person_names),
        )
        .route(
            "/api/corpora/{corpus_id}/person-names/run",
            post(run_person_names),
        )
        .route(
            "/api/corpora/{corpus_id}/person-names/corrections",
            post(correct_person_name),
        )
        .route(
            "/api/corpora/{corpus_id}/people/{person_id}/occurrences",
            get(person_occurrences),
        )
}

async fn get_face_matches(
    State(state): State<WebContext>,
    AxumPath(corpus): AxumPath<Uuid>,
) -> Result<Json<crate::face_matching::FaceMatchReview>, ApiError> {
    let pool = state.pool().await?;
    crate::face_matching::review_face_matches(&pool, corpus)
        .await
        .map(Json)
        .map_err(ApiError::corpus)
}

async fn run_face_matches(
    State(state): State<WebContext>,
    AxumPath(corpus): AxumPath<Uuid>,
) -> Result<Json<crate::face_matching::FaceMatchReview>, ApiError> {
    let pool = state.pool().await?;
    let report = crate::face_matching::match_corpus_faces(&pool, corpus)
        .await
        .map_err(ApiError::corpus)?;
    crate::person_names::infer_person_names(&pool, corpus)
        .await
        .map_err(ApiError::corpus)?;
    Ok(Json(report))
}

async fn correct_face_matches(
    State(state): State<WebContext>,
    AxumPath(corpus): AxumPath<Uuid>,
    Json(input): Json<crate::face_matching::FaceCorrectionRequest>,
) -> Result<Json<crate::face_matching::FaceMatchReview>, ApiError> {
    let pool = state.pool().await?;
    crate::face_matching::correct_face_matches(&pool, corpus, input)
        .await
        .map(Json)
        .map_err(ApiError::correction::<crate::face_matching::CorrectionInputError>)
}

type VoiceReview = Result<Json<crate::voice_matching::VoiceMatchReview>, ApiError>;

async fn get_voice_matches(
    State(state): State<WebContext>,
    AxumPath(corpus): AxumPath<Uuid>,
) -> VoiceReview {
    let pool = state.pool().await?;
    crate::voice_matching::review_voice_matches(&pool, corpus)
        .await
        .map(Json)
        .map_err(ApiError::corpus)
}

async fn run_voice_matches(
    State(state): State<WebContext>,
    AxumPath(corpus): AxumPath<Uuid>,
) -> VoiceReview {
    let pool = state.pool().await?;
    let report = crate::voice_matching::match_corpus_voices(&pool, corpus)
        .await
        .map_err(ApiError::corpus)?;
    // Voice people can now take names from spoken self-introductions.
    crate::person_names::infer_person_names(&pool, corpus)
        .await
        .map_err(ApiError::corpus)?;
    Ok(Json(report))
}

async fn correct_voice_matches(
    State(state): State<WebContext>,
    AxumPath(corpus): AxumPath<Uuid>,
    Json(input): Json<crate::voice_matching::VoiceCorrectionRequest>,
) -> VoiceReview {
    let pool = state.pool().await?;
    crate::voice_matching::correct_voice_matches(&pool, corpus, input)
        .await
        .map(Json)
        .map_err(ApiError::correction::<crate::voice_matching::VoiceCorrectionInputError>)
}

async fn review_face_voice_link(
    State(state): State<WebContext>,
    AxumPath(corpus): AxumPath<Uuid>,
    Json(input): Json<crate::voice_matching::FaceLinkRequest>,
) -> VoiceReview {
    let pool = state.pool().await?;
    let report = crate::voice_matching::review_face_voice_link(&pool, corpus, input)
        .await
        .map_err(ApiError::correction::<crate::voice_matching::VoiceCorrectionInputError>)?;
    // A confirmed link merges two people, whose names are then recomputed together.
    crate::person_names::infer_person_names(&pool, corpus)
        .await
        .map_err(ApiError::corpus)?;
    Ok(Json(report))
}

async fn get_person_names(
    State(state): State<WebContext>,
    AxumPath(corpus): AxumPath<Uuid>,
) -> Result<Json<crate::person_names::PersonNamesReport>, ApiError> {
    let pool = state.pool().await?;
    crate::person_names::review_person_names(&pool, corpus)
        .await
        .map(Json)
        .map_err(ApiError::corpus)
}

async fn run_person_names(
    State(state): State<WebContext>,
    AxumPath(corpus): AxumPath<Uuid>,
) -> Result<Json<crate::person_names::PersonNamesReport>, ApiError> {
    let pool = state.pool().await?;
    crate::person_names::infer_person_names(&pool, corpus)
        .await
        .map(Json)
        .map_err(ApiError::corpus)
}

async fn correct_person_name(
    State(state): State<WebContext>,
    AxumPath(corpus): AxumPath<Uuid>,
    Json(input): Json<crate::person_names::NameCorrectionRequest>,
) -> Result<Json<crate::person_names::PersonNamesReport>, ApiError> {
    let pool = state.pool().await?;
    crate::person_names::correct_person_name(&pool, corpus, input)
        .await
        .map(Json)
        .map_err(ApiError::correction::<crate::person_names::NameCorrectionInputError>)
}

async fn person_occurrences(
    State(state): State<WebContext>,
    AxumPath((corpus_id, person_id)): AxumPath<(Uuid, Uuid)>,
) -> Result<Json<PersonOccurrencesReport>, ApiError> {
    let pool = state.pool().await?;
    crate::entities::person_occurrences(&pool, corpus_id, person_id)
        .await
        .map(Json)
        .map_err(ApiError::corpus)
}
