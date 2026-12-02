use crate::lobby::ApiError;
use axum::{
    body::Body,
    http::{HeaderMap, Request, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
};
use tokio::io::AsyncReadExt;
use tower::ServiceExt;
use tower_http::services::ServeFile;

pub const PHOTO_LIMIT: usize = 8 * 1024 * 1024;
pub const MEDIA_LIMIT: usize = 250 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Media {
    pub id: String,
    pub mime: String,
    pub bytes: usize,
}

fn unsupported() -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "UNSUPPORTED_MEDIA")
}

fn missing() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "ASSET_NOT_FOUND")
}

pub fn storage() -> ApiError {
    ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE_ERROR")
}

fn mime(data: &[u8]) -> Result<&'static str, ApiError> {
    match data {
        bytes if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => Ok("image/png"),
        bytes if bytes.starts_with(b"\xff\xd8\xff") => Ok("image/jpeg"),
        bytes if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") => Ok("image/gif"),
        bytes if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") => {
            Ok("image/webp")
        }
        bytes if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE") => Ok("audio/wav"),
        bytes if bytes.starts_with(b"OggS") => Ok("audio/ogg"),
        bytes
            if bytes.starts_with(b"ID3")
                || (bytes.len() >= 3 && bytes[0] == 0xff && bytes[1] & 0xe0 == 0xe0) =>
        {
            Ok("audio/mpeg")
        }
        [0x1a, 0x45, 0xdf, 0xa3, ..] => Ok("video/webm"),
        bytes if bytes.get(4..8) == Some(b"ftyp") => Ok("video/mp4"),
        _ => Err(unsupported()),
    }
}

pub fn is_picture(mime: &str) -> bool {
    mime.starts_with("image/")
}

pub fn copy_and_hash(
    mut input: impl Read,
    mut output: impl Write,
    max_bytes: usize,
    check: &dyn Fn() -> Result<(), ApiError>,
) -> Result<Media, ApiError> {
    check()?;
    let mut prefix = Vec::with_capacity(12);
    input
        .by_ref()
        .take(12)
        .read_to_end(&mut prefix)
        .map_err(|_| unsupported())?;
    let mime = mime(&prefix)?;
    let limit = max_bytes.min(if is_picture(mime) {
        PHOTO_LIMIT
    } else {
        MEDIA_LIMIT
    });
    let mut hash = Sha256::new();
    hash.update(&prefix);
    output.write_all(&prefix).map_err(|_| storage())?;
    let mut bytes = prefix.len();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        check()?;
        let n = input.read(&mut buffer).map_err(|_| unsupported())?;
        if n == 0 {
            break;
        }
        bytes += n;
        if bytes > limit {
            return Err(ApiError::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                "MEDIA_TOO_LARGE",
            ));
        }
        hash.update(&buffer[..n]);
        output.write_all(&buffer[..n]).map_err(|_| storage())?;
    }
    if bytes > limit {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "MEDIA_TOO_LARGE",
        ));
    }
    Ok(Media {
        id: format!("{:x}", hash.finalize()),
        mime: mime.into(),
        bytes,
    })
}

pub fn valid_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub fn open(folder: &Path, id: &str) -> Result<File, ApiError> {
    if !valid_id(id) {
        return Err(missing());
    }
    File::open(folder.join(id)).map_err(|_| missing())
}

pub fn inspect(
    folder: &Path,
    id: &str,
    check: &dyn Fn() -> Result<(), ApiError>,
) -> Result<Media, ApiError> {
    copy_and_hash(open(folder, id)?, std::io::sink(), MEDIA_LIMIT, check)
}

pub fn media_type(folder: &Path, id: &str) -> Result<&'static str, ApiError> {
    let mut prefix = Vec::with_capacity(12);
    open(folder, id)?
        .take(12)
        .read_to_end(&mut prefix)
        .map_err(|_| missing())?;
    mime(&prefix)
}

pub fn install(
    incoming: tempfile::NamedTempFile,
    media: &Media,
    folder: &Path,
    check: &dyn Fn() -> Result<(), ApiError>,
) -> Result<(), ApiError> {
    let target = folder.join(&media.id);
    if inspect(folder, &media.id, check).is_ok_and(|existing| existing == *media) {
        return Ok(());
    }
    check()?;
    incoming.persist(target).map_err(|_| storage())?;
    Ok(())
}

pub async fn serve(folder: &Path, id: &str, headers: &HeaderMap) -> Result<Response, ApiError> {
    if !valid_id(id) {
        return Err(missing());
    }
    let path = folder.join(id);
    let file = tokio::fs::File::open(&path).await.map_err(|_| missing())?;
    let mut signature = Vec::with_capacity(12);
    file.take(12)
        .read_to_end(&mut signature)
        .await
        .map_err(|_| missing())?;
    let content_type = mime(&signature)?.parse().map_err(|_| unsupported())?;
    let request = Request::builder()
        .body(Body::empty())
        .map_err(|_| storage())?;
    let mut request = request;
    if let Some(range) = headers.get(header::RANGE) {
        request.headers_mut().insert(header::RANGE, range.clone());
    }
    let mut response = ServeFile::new_with_mime(path, &content_type)
        .oneshot(request)
        .await
        .map_err(|_| storage())?
        .into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, "private, no-store".parse().unwrap());
    response
        .headers_mut()
        .insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    Ok(response)
}
