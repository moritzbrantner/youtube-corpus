//! The frontend build embedded in the binary.

use axum::body::Body;
use axum::http::{header, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "dist/"]
struct WebAssets;

pub(super) async fn static_asset(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let asset_path = if path.is_empty() { "index.html" } else { path };
    if let Some(asset) = WebAssets::get(asset_path) {
        return asset_response(asset_path, asset.data.into_owned());
    }
    // The bundle uses relative asset URLs (`base: "./"`), which resolve below nested app routes
    // such as `/videos/<id>/moments/...`; serve those from the bundle root.
    let mut rest = asset_path;
    while let Some((_, tail)) = rest.split_once('/') {
        if let Some(asset) = WebAssets::get(tail) {
            return asset_response(tail, asset.data.into_owned());
        }
        rest = tail;
    }

    if let Some(asset) = WebAssets::get("index.html") {
        return asset_response("index.html", asset.data.into_owned());
    }

    (
        StatusCode::NOT_FOUND,
        "frontend assets were not found; run `bun run build` before starting the server",
    )
        .into_response()
}

fn asset_response(path: &str, bytes: Vec<u8>) -> Response {
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let mut response = Response::new(Body::from(bytes));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(mime.as_ref()).unwrap_or(HeaderValue::from_static("text/plain")),
    );
    response
}
