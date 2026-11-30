use crate::{
    assets::{self, Photo},
    lobby::ApiError,
    pack::Draft,
};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io::{Cursor, Read, Write},
    path::Path,
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

pub const LIMIT: usize = 16 * 1024 * 1024;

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

pub fn encode(pack: Draft, folder: &Path) -> Result<Vec<u8>, ApiError> {
    let mut ids: Vec<_> = pack.photo_ids().into_iter().collect();
    ids.sort_unstable();
    let mut photos = Vec::new();
    let mut bytes = 0;
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for id in ids {
        let content = assets::get(folder, id)?;
        let photo = assets::describe(&content)?;
        if photo.id != id {
            return Err(invalid());
        }
        bytes += content.len();
        if bytes > LIMIT {
            return Err(invalid());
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
    if body.len() + bytes > LIMIT {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "ARCHIVE_TOO_LARGE",
        ));
    }
    writer
        .start_file("manifest.json", SimpleFileOptions::default())
        .map_err(|_| invalid())?;
    writer.write_all(&body).map_err(|_| invalid())?;
    Ok(writer.finish().map_err(|_| invalid())?.into_inner())
}

pub fn decode(bytes: &[u8], folder: &Path, play: bool) -> Result<Draft, ApiError> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|_| invalid())?;
    let body = entry(&mut archive, "manifest.json", LIMIT)?;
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
    let mut checked = Vec::new();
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
            assets::PHOTO_LIMIT.min(LIMIT - unpacked),
        )?;
        unpacked += content.len();
        if assets::describe(&content)? != *photo {
            return Err(invalid());
        }
        checked.push((photo, content));
    }
    if declared != required {
        return Err(invalid());
    }
    for (photo, content) in checked {
        assets::put(folder, photo, &content)
            .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE_ERROR"))?;
    }
    Ok(manifest.pack)
}

fn entry(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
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
