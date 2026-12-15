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
pub const MATROSKA_MIME: &str = "video/x-matroska";
const SIGNATURE_LIMIT: usize = 4096;
const EBML_HEADER_ID: &[u8] = b"\x1a\x45\xdf\xa3";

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
        bytes if bytes.starts_with(EBML_HEADER_ID) => match ebml_doctype(bytes) {
            Some(b"webm") => Ok("video/webm"),
            Some(b"matroska") => Ok(MATROSKA_MIME),
            _ => Err(unsupported()),
        },
        bytes if bytes.get(4..8) == Some(b"ftyp") => Ok("video/mp4"),
        _ => Err(unsupported()),
    }
}

fn ebml_vint(input: &mut &[u8], max_width: usize, keep_marker: bool) -> Option<u64> {
    let first = *input.first()?;
    let width = first.leading_zeros() as usize + 1;
    if width > max_width {
        return None;
    }
    let (encoded, rest) = input.split_at_checked(width)?;
    *input = rest;
    let first = if keep_marker {
        first
    } else {
        (u16::from(first) & (0xff >> width)) as u8
    };
    Some(encoded[1..].iter().fold(u64::from(first), |value, byte| {
        (value << 8) | u64::from(*byte)
    }))
}

fn ebml_doctype(data: &[u8]) -> Option<&[u8]> {
    let mut header = data.strip_prefix(EBML_HEADER_ID)?;
    let size = usize::try_from(ebml_vint(&mut header, 8, false)?).ok()?;
    header = header.get(..size)?;
    while !header.is_empty() {
        let id = ebml_vint(&mut header, 4, true)?;
        let size = usize::try_from(ebml_vint(&mut header, 8, false)?).ok()?;
        let (value, rest) = header.split_at_checked(size)?;
        if id == 0x4282 {
            return Some(value);
        }
        header = rest;
    }
    None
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
    let mut prefix = Vec::with_capacity(SIGNATURE_LIMIT);
    input
        .by_ref()
        .take(SIGNATURE_LIMIT as u64)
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
    let mut prefix = Vec::with_capacity(SIGNATURE_LIMIT);
    open(folder, id)?
        .take(SIGNATURE_LIMIT as u64)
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
    let mut signature = Vec::with_capacity(SIGNATURE_LIMIT);
    file.take(SIGNATURE_LIMIT as u64)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_matroska_and_webm_by_the_ebml_document_type() {
        let mkv = b"\x1a\x45\xdf\xa3\x8f\x42\x86\x81\x01\x42\x82\x88matroska";
        let webm = b"\x1a\x45\xdf\xa3\x87\x42\x82\x84webm";
        assert_eq!(mime(mkv).unwrap(), MATROSKA_MIME);
        assert_eq!(mime(webm).unwrap(), "video/webm");
        assert!(mime(&mkv[..mkv.len() - 1]).is_err());
        assert!(mime(b"\x1a\x45\xdf\xa3\x87\x42\x82\x84test").is_err());

        let mut copied = Vec::new();
        let asset = copy_and_hash(&mkv[..], &mut copied, MEDIA_LIMIT, &|| Ok(())).unwrap();
        assert_eq!(asset.mime, MATROSKA_MIME);
        assert_eq!(copied, mkv);
    }
}
