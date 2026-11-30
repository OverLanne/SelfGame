use crate::{lobby::ApiError, pack::Draft};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io::{Cursor, Read, Write},
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

pub const LIMIT: usize = 16 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Manifest {
    format_version: u32,
    draft: bool,
    pack: Draft,
}

fn invalid() -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "INVALID_ARCHIVE")
}

pub fn encode(pack: Draft) -> Result<Vec<u8>, ApiError> {
    let draft = !pack.ready();
    let body = serde_json::to_vec(&Manifest {
        format_version: 1,
        draft,
        pack,
    })
    .map_err(|_| invalid())?;
    if body.len() > LIMIT {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "ARCHIVE_TOO_LARGE",
        ));
    }
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file("manifest.json", SimpleFileOptions::default())
        .map_err(|_| invalid())?;
    writer.write_all(&body).map_err(|_| invalid())?;
    Ok(writer.finish().map_err(|_| invalid())?.into_inner())
}

pub fn decode(bytes: &[u8]) -> Result<Draft, ApiError> {
    Ok(read(bytes)?.pack)
}

pub fn decode_game(bytes: &[u8]) -> Result<Draft, ApiError> {
    let manifest = read(bytes)?;
    if manifest.draft || !manifest.pack.ready() {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "PACK_INCOMPLETE",
        ));
    }
    Ok(manifest.pack)
}

fn read(bytes: &[u8]) -> Result<Manifest, ApiError> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|_| invalid())?;
    if archive.len() != 1 {
        return Err(invalid());
    }
    let file = archive.by_index(0).map_err(|_| invalid())?;
    if file.name() != "manifest.json" || !file.is_file() || file.size() > LIMIT as u64 {
        return Err(invalid());
    }
    let mut body = Vec::new();
    file.take((LIMIT + 1) as u64)
        .read_to_end(&mut body)
        .map_err(|_| invalid())?;
    if body.len() > LIMIT {
        return Err(invalid());
    }
    let manifest: Manifest = serde_json::from_slice(&body).map_err(|_| invalid())?;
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
    for topic in &pack.topics {
        if !ids.insert(topic.id)
            || topic.name.chars().count() > 120
            || topic.questions.len() > 100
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
