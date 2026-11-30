use crate::lobby::ApiError;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{io, path::Path};
use uuid::Uuid;

pub const PHOTO_LIMIT: usize = 8 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Photo {
    pub id: String,
    pub mime: String,
    pub bytes: usize,
}

fn unsupported() -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "UNSUPPORTED_PHOTO")
}

pub fn describe(data: &[u8]) -> Result<Photo, ApiError> {
    if data.len() > PHOTO_LIMIT {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "PHOTO_TOO_LARGE",
        ));
    }
    let mime = match data {
        bytes if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => "image/png",
        bytes if bytes.starts_with(b"\xff\xd8\xff") => "image/jpeg",
        bytes if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") => "image/gif",
        bytes if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") => "image/webp",
        _ => return Err(unsupported()),
    };
    let id = format!("{:x}", Sha256::digest(data));
    Ok(Photo {
        id,
        mime: mime.into(),
        bytes: data.len(),
    })
}

pub fn valid_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub fn put(folder: &Path, photo: &Photo, content: &[u8]) -> io::Result<()> {
    let target = folder.join(&photo.id);

    let temporary = folder.join(format!(".{}", Uuid::new_v4()));
    let result =
        std::fs::write(&temporary, content).and_then(|_| std::fs::rename(&temporary, target));
    if result.is_err() {
        let _ = std::fs::remove_file(temporary);
    }
    result
}

pub fn get(folder: &Path, id: &str) -> Result<Vec<u8>, ApiError> {
    if !valid_id(id) {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "ASSET_NOT_FOUND"));
    }
    use std::io::Read;
    let file = std::fs::File::open(folder.join(id))
        .map_err(|_| ApiError::new(StatusCode::NOT_FOUND, "ASSET_NOT_FOUND"))?;
    let mut bytes = Vec::new();
    file.take((PHOTO_LIMIT + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "INVALID_PHOTO"))?;
    if bytes.len() > PHOTO_LIMIT {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "INVALID_PHOTO",
        ));
    }
    Ok(bytes)
}
