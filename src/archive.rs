use crate::{
    assets::{self, Photo},
    lobby::ApiError,
    pack::Draft,
};
use axum::{
    body::Body,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::File,
    io::{Read, Seek, Write},
    path::Path,
};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use tokio_util::io::ReaderStream;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const MANIFEST_LIMIT: usize = 16 * 1024 * 1024;
const UNPACKED_LIMIT: usize = 2 * 1024 * 1024 * 1024;
const UPLOAD_LIMIT: usize = UNPACKED_LIMIT + 4 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Manifest {
    format_version: u32,
    draft: bool,
    pack: Draft,
    #[serde(default)]
    media: Vec<Photo>,
}

fn invalid() -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "INVALID_ARCHIVE")
}

fn storage() -> ApiError {
    ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE_ERROR")
}

fn too_large() -> ApiError {
    ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "ARCHIVE_TOO_LARGE")
}

pub async fn receive(body: Body, folder: &Path) -> Result<File, ApiError> {
    let folder = folder.to_owned();
    let file = tokio::task::spawn_blocking(move || tempfile::tempfile_in(folder))
        .await
        .map_err(|_| storage())?
        .map_err(|_| storage())?;
    let mut file = tokio::fs::File::from_std(file);
    let mut stream = body.into_data_stream();
    let mut size = 0usize;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| invalid())?;
        size = size
            .checked_add(chunk.len())
            .filter(|size| *size <= UPLOAD_LIMIT)
            .ok_or_else(too_large)?;
        file.write_all(&chunk).await.map_err(|_| storage())?;
    }
    file.flush().await.map_err(|_| storage())?;
    file.rewind().await.map_err(|_| storage())?;
    Ok(file.into_std().await)
}

pub async fn response(file: File) -> Result<Response, ApiError> {
    let size = file.metadata().map_err(|_| storage())?.len();
    let mut file = tokio::fs::File::from_std(file);
    file.rewind().await.map_err(|_| storage())?;
    let body = Body::from_stream(ReaderStream::with_capacity(file, 64 * 1024));
    Ok((
        [
            (header::CONTENT_TYPE, "application/zip".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=pack.zip".to_owned(),
            ),
            (header::CONTENT_LENGTH, size.to_string()),
            (header::CACHE_CONTROL, "private, no-store".to_owned()),
        ],
        body,
    )
        .into_response())
}

pub fn encode(pack: Draft, folder: &Path) -> Result<File, ApiError> {
    let mut ids: Vec<_> = pack.photo_ids().into_iter().collect();
    ids.sort_unstable();
    let mut photos = Vec::new();
    let mut bytes = 0;
    let mut writer = ZipWriter::new(tempfile::tempfile_in(folder).map_err(|_| storage())?);
    for id in ids {
        let content = assets::get(folder, id)?;
        let photo = assets::describe(&content)?;
        if photo.id != id {
            return Err(invalid());
        }
        bytes += content.len();
        if bytes > UNPACKED_LIMIT {
            return Err(too_large());
        }
        writer
            .start_file(
                format!("media/{id}"),
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
            )
            .map_err(|_| invalid())?;
        writer.write_all(&content).map_err(|_| invalid())?;
        photos.push(photo);
    }
    let body = serde_json::to_vec(&Manifest {
        format_version: 1,
        draft: !pack.ready(),
        pack,
        media: photos,
    })
    .map_err(|_| invalid())?;
    if body.len() > MANIFEST_LIMIT || body.len() + bytes > UNPACKED_LIMIT {
        return Err(too_large());
    }
    writer
        .start_file("manifest.json", SimpleFileOptions::default())
        .map_err(|_| invalid())?;
    writer.write_all(&body).map_err(|_| invalid())?;
    writer.finish().map_err(|_| storage())
}

pub fn decode(file: File, folder: &Path, play: bool) -> Result<Draft, ApiError> {
    let mut archive = ZipArchive::new(file).map_err(|_| invalid())?;
    let body = entry(&mut archive, "manifest.json", MANIFEST_LIMIT)?;
    let manifest = read(&body)?;
    if play && (manifest.draft || !manifest.pack.ready()) {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "PACK_INCOMPLETE",
        ));
    }
    if archive.len() != manifest.media.len() + 1 {
        return Err(invalid());
    }
    let mut declared = HashSet::new();
    let required = manifest.pack.photo_ids();
    let mut unpacked = body.len();
    let staging = tempfile::tempdir_in(folder).map_err(|_| storage())?;
    let mut staged = Vec::new();
    for photo in &manifest.media {
        if !assets::valid_id(&photo.id)
            || !declared.insert(photo.id.as_str())
            || !required.contains(photo.id.as_str())
        {
            return Err(invalid());
        }
        let content = entry(
            &mut archive,
            &format!("media/{}", photo.id),
            assets::PHOTO_LIMIT.min(UNPACKED_LIMIT - unpacked),
        )?;
        unpacked += content.len();
        if assets::describe(&content)? != *photo {
            return Err(invalid());
        }
        if !assets::same_file(folder, &photo.id, &content) {
            std::fs::write(staging.path().join(&photo.id), content).map_err(|_| storage())?;
            staged.push(&photo.id);
        }
    }
    if declared != required {
        return Err(invalid());
    }
    for id in staged {
        std::fs::rename(staging.path().join(id), folder.join(id)).map_err(|_| storage())?;
    }
    Ok(manifest.pack)
}

fn entry<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
    limit: usize,
) -> Result<Vec<u8>, ApiError> {
    let file = archive.by_name(name).map_err(|_| invalid())?;
    if !file.is_file() || file.size() > limit as u64 {
        return Err(invalid());
    }
    let mut content = Vec::new();
    file.take((limit + 1) as u64)
        .read_to_end(&mut content)
        .map_err(|_| invalid())?;
    if content.len() > limit {
        return Err(invalid());
    }
    Ok(content)
}

fn read(bytes: &[u8]) -> Result<Manifest, ApiError> {
    let manifest: Manifest = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    let pack = &manifest.pack;
    let mut ids = HashSet::new();
    if manifest.format_version != 1
        || !(1..=20).contains(&pack.rounds.len())
        || pack.title.chars().count() > 120
        || pack.topics.len() > 200
        || !pack.rounds.iter().all(|id| ids.insert(*id))
    {
        return Err(invalid());
    }
    let mut cursor_found = pack.cursor.is_none();
    let mut pool_slots = HashSet::new();
    let mut round_slots = HashSet::new();
    for topic in &pack.topics {
        if !ids.insert(topic.id)
            || topic.name.chars().count() > 120
            || topic.questions.len() > 100
            || topic
                .pool_slot
                .is_some_and(|slot| slot >= 200 || !pool_slots.insert(slot))
            || topic.round_slot.is_some_and(|slot| {
                slot >= 200
                    || topic
                        .round_id
                        .is_some_and(|id| !round_slots.insert((id, slot)))
            })
            || topic.round_id.is_some_and(|id| !pack.rounds.contains(&id))
        {
            return Err(invalid());
        }
        let mut positions = HashSet::new();
        for question in &topic.questions {
            if !ids.insert(question.id)
                || question.prompt.chars().count() > 4000
                || question.answer.chars().count() > 4000
                || question.slot.is_some_and(|slot| {
                    slot >= 100 || !positions.insert((question.difficulty, slot))
                })
            {
                return Err(invalid());
            }
            cursor_found |= pack.cursor == Some(question.id);
        }
    }
    if !cursor_found {
        return Err(invalid());
    }
    Ok(manifest)
}
