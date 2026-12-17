use crate::{
    assets::{self, Media},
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
    collections::{HashMap, HashSet},
    fs::File,
    io::{Read, Seek, Write},
    path::Path,
};
use tokio::io::{AsyncSeekExt, AsyncWriteExt, BufWriter};
use tokio_util::{io::ReaderStream, sync::CancellationToken};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const MANIFEST_LIMIT: usize = 16 * 1024 * 1024;
const UNPACKED_LIMIT: usize = 2 * 1024 * 1024 * 1024;
const UPLOAD_LIMIT: usize = UNPACKED_LIMIT + 4 * 1024 * 1024;
const UPLOAD_IDLE: std::time::Duration = std::time::Duration::from_secs(30);
const UPLOAD_TOTAL: std::time::Duration = std::time::Duration::from_secs(15 * 60);
const PREPARE_LIMIT: std::time::Duration = std::time::Duration::from_secs(120);
const DOWNLOAD_IDLE: std::time::Duration = std::time::Duration::from_secs(30);
const DOWNLOAD_TOTAL: std::time::Duration = std::time::Duration::from_secs(17 * 60);

fn upload_timeout() -> ApiError {
    ApiError::new(StatusCode::REQUEST_TIMEOUT, "UPLOAD_TIMEOUT")
}

fn preparation_timeout() -> ApiError {
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "PREPARATION_TIMEOUT")
}

pub async fn prepare<T: Send + 'static>(
    operation: impl FnOnce(&dyn Fn() -> Result<(), ApiError>) -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    let cancelled = CancellationToken::new();
    let _guard = cancelled.clone().drop_guard();
    let deadline = std::time::Instant::now() + PREPARE_LIMIT;
    let worker = tokio::task::spawn_blocking(move || {
        let check = || {
            if cancelled.is_cancelled() || std::time::Instant::now() >= deadline {
                Err(preparation_timeout())
            } else {
                Ok(())
            }
        };
        check()?;
        let result = operation(&check)?;
        check()?;
        Ok(result)
    });
    tokio::time::timeout_at(deadline.into(), worker)
        .await
        .map_err(|_| preparation_timeout())?
        .map_err(|_| storage())?
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Manifest {
    format_version: u32,
    draft: bool,
    pack: Draft,
    #[serde(default)]
    media: Vec<Media>,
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
    receive_limited(body, folder, UPLOAD_LIMIT).await
}

pub async fn receive_limited(body: Body, folder: &Path, limit: usize) -> Result<File, ApiError> {
    tokio::time::timeout(UPLOAD_TOTAL, receive_stream(body, folder, limit))
        .await
        .map_err(|_| upload_timeout())?
}

async fn receive_stream(body: Body, folder: &Path, limit: usize) -> Result<File, ApiError> {
    let folder = folder.to_owned();
    let file = tokio::task::spawn_blocking(move || tempfile::tempfile_in(folder))
        .await
        .map_err(|_| storage())?
        .map_err(|_| storage())?;
    let mut file = BufWriter::with_capacity(256 * 1024, tokio::fs::File::from_std(file));
    let mut stream = body.into_data_stream();
    let mut size = 0usize;
    while let Some(chunk) = tokio::time::timeout(UPLOAD_IDLE, stream.next())
        .await
        .map_err(|_| upload_timeout())?
    {
        let chunk = chunk.map_err(|_| invalid())?;
        size = size
            .checked_add(chunk.len())
            .filter(|size| *size <= limit)
            .ok_or_else(too_large)?;
        file.write_all(&chunk).await.map_err(|_| storage())?;
    }
    file.flush().await.map_err(|_| storage())?;
    file.rewind().await.map_err(|_| storage())?;
    Ok(file.into_inner().into_std().await)
}

// Use the final compressed entries, including manifest.json, after media deduplication.
pub fn file_ends(file: &File) -> Result<Vec<u64>, ApiError> {
    let mut zip = ZipArchive::new(file).map_err(|_| storage())?;
    let mut ends = Vec::with_capacity(zip.len());
    for index in 0..zip.len() {
        let entry = zip.by_index_raw(index).map_err(|_| storage())?;
        ends.push(entry.data_start() + entry.compressed_size());
    }
    ends.sort_unstable();
    Ok(ends)
}

pub async fn response(
    file: File,
    size: u64,
    filename: &str,
    permit: tokio::sync::OwnedSemaphorePermit,
) -> Result<Response, ApiError> {
    let mut file = tokio::fs::File::from_std(file);
    file.rewind().await.map_err(|_| storage())?;
    let body = stream_download(file, permit, DOWNLOAD_IDLE, DOWNLOAD_TOTAL);
    Ok((download_headers(size, filename), body).into_response())
}

fn stream_download(
    file: tokio::fs::File,
    permit: tokio::sync::OwnedSemaphorePermit,
    idle: std::time::Duration,
    total: std::time::Duration,
) -> Body {
    let (sender, receiver) = tokio::sync::mpsc::channel(2);
    tokio::spawn(async move {
        let _permit = permit;
        let mut reader = ReaderStream::with_capacity(file, 64 * 1024);
        let deadline = tokio::time::Instant::now() + total;
        loop {
            let read_until = deadline.min(tokio::time::Instant::now() + idle);
            let chunk = tokio::select! {
                _ = sender.closed() => break,
                result = tokio::time::timeout_at(read_until, reader.next()) => match result {
                    Ok(Some(chunk)) => chunk,
                    _ => break,
                }
            };
            let write_until = deadline.min(tokio::time::Instant::now() + idle);
            if !matches!(
                tokio::time::timeout_at(write_until, sender.send(chunk)).await,
                Ok(Ok(()))
            ) {
                break;
            }
        }
    });
    Body::from_stream(futures_util::stream::unfold(
        receiver,
        |mut receiver| async move { receiver.recv().await.map(|chunk| (chunk, receiver)) },
    ))
}

pub fn download_headers(size: u64, filename: &str) -> [(header::HeaderName, String); 4] {
    let name = filename
        .trim()
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '/' | '\\'))
        .take(200)
        .collect::<String>();
    let encoded = name
        .as_bytes()
        .iter()
        .map(|&byte| {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_') {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect::<String>();
    [
        (header::CONTENT_TYPE, "application/zip".to_owned()),
        (
            header::CONTENT_DISPOSITION,
            if encoded.is_empty() {
                "attachment; filename=pack.zip".into()
            } else {
                format!("attachment; filename=pack.zip; filename*=UTF-8''{encoded}")
            },
        ),
        (header::CONTENT_LENGTH, size.to_string()),
        (header::CACHE_CONTROL, "private, no-store".to_owned()),
    ]
}

// Try lossless ZIP compression without buffering large recordings in RAM.
// A short probe skips expensive full passes on already compressed media.
fn write_media(
    writer: &mut ZipWriter<File>,
    source: &mut File,
    media: &Media,
    limit: usize,
    optimize: bool,
    check: &dyn Fn() -> Result<(), ApiError>,
) -> Result<(), ApiError> {
    let name = format!("media/{}", media.id);
    let wav = media.mime == "audio/wav";
    let deflate = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level((!wav).then_some(1));
    let mut try_deflate = optimize || wav;
    if try_deflate && media.bytes > 256 * 1024 && !wav {
        let mut probe = ZipWriter::new(std::io::Cursor::new(Vec::new()));
        probe.start_file("sample", deflate).map_err(|_| storage())?;
        let sampled =
            std::io::copy(&mut source.take(64 * 1024), &mut probe).map_err(|_| storage())?;
        source.rewind().map_err(|_| storage())?;
        try_deflate = probe.finish().map_err(|_| storage())?.position() < sampled;
    }
    if try_deflate {
        let mut trial = ZipWriter::new(tempfile::spooled_tempfile(1024 * 1024));
        trial.start_file(&name, deflate).map_err(|_| storage())?;
        if assets::copy_and_hash(&mut *source, &mut trial, limit, check)? != *media {
            return Err(invalid());
        }
        let mut archive = trial.finish_into_readable().map_err(|_| storage())?;
        let entry = archive.by_index(0).map_err(|_| storage())?;
        check()?;
        if entry.compressed_size() < entry.size() {
            writer.raw_copy_file(entry).map_err(|_| storage())?;
            return Ok(());
        }
        source.rewind().map_err(|_| storage())?;
    }
    writer
        .start_file(
            name,
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )
        .map_err(|_| storage())?;
    if assets::copy_and_hash(source, writer, limit, check)? != *media {
        return Err(invalid());
    }
    Ok(())
}

pub fn encode(
    mut pack: Draft,
    folder: &Path,
    check: &dyn Fn() -> Result<(), ApiError>,
) -> Result<File, ApiError> {
    // The editor keeps the full draft. A playable ZIP only needs visible topics.
    let draft = !pack.ready();
    if !draft {
        let playable: HashSet<_> = pack.active_topics().map(|topic| topic.id).collect();
        pack.topics.retain(|topic| playable.contains(&topic.id));
        pack.warmup.topics.retain(|topic| !topic.hidden);
        if pack
            .warmup
            .selected
            .is_some_and(|id| !pack.warmup.topics.iter().any(|t| t.id == id))
        {
            pack.warmup.selected = None;
        }
        pack.cursor = pack.cursor.filter(|id| {
            pack.topics
                .iter()
                .any(|topic| topic.questions.iter().any(|question| question.id == *id))
        });
    }
    let mut ids: Vec<_> = pack.photo_ids().into_iter().map(str::to_owned).collect();
    ids.sort_unstable();
    let mut photos = Vec::new();
    let mut replacements = HashMap::new();
    let mut written = HashSet::new();
    let mut bytes = 0;
    let mut writer = ZipWriter::new(tempfile::tempfile_in(folder).map_err(|_| storage())?);
    // Timed excerpts refer to the timeline of the original file.
    let timed_ids: HashSet<_> = pack
        .topics
        .iter()
        .chain(&pack.warmup.topics)
        .flat_map(|t| &t.questions)
        .flat_map(|q| {
            [
                (q.clip(false) != Default::default())
                    .then_some(q.prompt_photo.as_deref())
                    .flatten(),
                (q.clip(true) != Default::default())
                    .then_some(q.answer_photo.as_deref())
                    .flatten(),
            ]
            .into_iter()
            .flatten()
        })
        .collect();
    let optimization_until = std::time::Instant::now() + std::time::Duration::from_secs(25);
    let optimization_check = || {
        check()?;
        if std::time::Instant::now() >= optimization_until {
            return Err(preparation_timeout());
        }
        Ok(())
    };
    for id in ids {
        check()?;
        let mut original = assets::open(folder, &id)?;
        let mime = assets::media_type(folder, &id)?;
        let size = original.metadata().map_err(|_| storage())?.len();
        let mut compact = if !timed_ids.contains(id.as_str()) && optimization_check().is_ok() {
            crate::media_compaction::smaller_file(
                &folder.join(&id),
                mime,
                size,
                &optimization_check,
            )
        } else {
            None
        };
        let optimized = compact.as_mut().and_then(|file| {
            let media =
                assets::copy_and_hash(&mut *file, std::io::sink(), assets::MEDIA_LIMIT, check)
                    .ok()?;
            file.rewind().ok()?;
            Some(media)
        });
        if optimized.is_none() {
            compact = None;
        }
        let photo = optimized.unwrap_or_else(|| Media {
            id: id.clone(),
            mime: mime.to_owned(),
            bytes: size as usize,
        });
        if photo.id != id || photo.mime == "image/avif" {
            replacements.insert(id, (photo.id.clone(), photo.mime.clone()));
        }
        if !written.insert(photo.id.clone()) {
            continue;
        }
        let source = compact.as_mut().unwrap_or(&mut original);
        write_media(
            &mut writer,
            source,
            &photo,
            UNPACKED_LIMIT - bytes,
            std::time::Instant::now() < optimization_until,
            check,
        )?;
        bytes += photo.bytes;
        photos.push(photo);
    }
    for card in pack
        .topics
        .iter_mut()
        .chain(&mut pack.warmup.topics)
        .flat_map(|t| &mut t.questions)
    {
        for (id, mime) in [
            (&mut card.prompt_photo, &mut card.prompt_mime),
            (&mut card.answer_photo, &mut card.answer_mime),
        ] {
            if let Some((new_id, new_mime)) = id.as_ref().and_then(|id| replacements.get(id)) {
                *id = Some(new_id.clone());
                *mime = Some(new_mime.clone());
            }
        }
    }
    check()?;
    let body = serde_json::to_vec(&Manifest {
        format_version: 1,
        draft,
        pack,
        media: photos,
    })
    .map_err(|_| invalid())?;
    if body.len() > MANIFEST_LIMIT || body.len() + bytes > UNPACKED_LIMIT {
        return Err(too_large());
    }
    writer
        .start_file(
            "manifest.json",
            SimpleFileOptions::default().compression_level(Some(1)),
        )
        .map_err(|_| invalid())?;
    writer.write_all(&body).map_err(|_| invalid())?;
    writer.finish().map_err(|_| storage())
}

type ImportTopic<'a> = (&'a str, usize, usize);

pub fn decode_with_progress(
    file: File,
    folder: &Path,
    play: bool,
    check: &dyn Fn() -> Result<(), ApiError>,
    mut notify: impl FnMut(u8, Option<ImportTopic<'_>>) -> Result<(), ApiError>,
) -> Result<Draft, ApiError> {
    let mut archive = ZipArchive::new(file).map_err(|_| invalid())?;
    let body = entry(&mut archive, "manifest.json", MANIFEST_LIMIT)?;
    let mut manifest = read(&body, &mut notify)?;
    if play {
        // The draft flag describes the export. Only the game copy hides unfinished topics.
        let playable = manifest
            .pack
            .playable_topics()
            .ok_or_else(|| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "PACK_INCOMPLETE"))?;
        for topic in &mut manifest.pack.topics {
            topic.hidden |= !playable.contains(&topic.id);
        }
    } else if !manifest.pack.favorites_fit() {
        return Err(invalid());
    }
    if archive.len() != manifest.media.len() + 1 {
        return Err(invalid());
    }
    let mut declared = HashSet::new();
    let required = manifest.pack.photo_ids();
    let mut unpacked = body.len();
    let mut staged = Vec::new();
    let mut types = std::collections::HashMap::new();
    let mut legacy_images = HashSet::new();
    notify(65, None)?;
    for (index, media) in manifest.media.iter().enumerate() {
        if index > 0 {
            notify((65 + index * 28 / manifest.media.len()) as u8, None)?;
        }
        if !assets::valid_id(&media.id)
            || !declared.insert(media.id.as_str())
            || !required.contains(media.id.as_str())
        {
            return Err(invalid());
        }
        let file = archive
            .by_name(&format!("media/{}", media.id))
            .map_err(|_| invalid())?;
        let limit = assets::MEDIA_LIMIT.min(UNPACKED_LIMIT - unpacked);
        if !file.is_file() || file.size() > limit as u64 {
            return Err(too_large());
        }
        // Legacy exports grouped EBML as WebM and all ftyp containers as MP4.
        let matches_declaration = |actual: &Media| {
            actual.id == media.id
                && actual.bytes == media.bytes
                && (actual.mime == media.mime
                    || (actual.mime == "image/avif" && media.mime == "video/mp4")
                    || (actual.mime == assets::MATROSKA_MIME && media.mime == "video/webm"))
        };
        let existing = assets::inspect(folder, &media.id, check)
            .is_ok_and(|current| matches_declaration(&current));
        check()?;
        let mut staging = if existing {
            None
        } else {
            Some(tempfile::NamedTempFile::new_in(folder).map_err(|_| storage())?)
        };
        let actual = match &mut staging {
            Some(file_out) => assets::copy_and_hash(file, file_out.as_file_mut(), limit, check)?,
            None => assets::copy_and_hash(file, std::io::sink(), limit, check)?,
        };
        if !matches_declaration(&actual) {
            return Err(invalid());
        }
        unpacked += actual.bytes;
        if media.mime == "video/mp4" && actual.mime == "image/avif" {
            legacy_images.insert(media.id.as_str());
        }
        types.insert(media.id.as_str(), actual.mime.clone());
        if let Some(staging) = staging {
            staged.push((staging, actual));
        }
    }
    if declared != required {
        return Err(invalid());
    }
    let mut pack = manifest.pack;
    for card in pack
        .topics
        .iter_mut()
        .chain(&mut pack.warmup.topics)
        .flat_map(|topic| &mut topic.questions)
    {
        // The legacy editor treated these AVIF files as recordings, sometimes
        // writing a clip even when both boundaries were left at their defaults.
        if card
            .prompt_photo
            .as_deref()
            .is_some_and(|id| legacy_images.contains(id))
        {
            card.prompt_clip = None;
            card.cutoff_ms = None;
        }
        if card
            .answer_photo
            .as_deref()
            .is_some_and(|id| legacy_images.contains(id))
        {
            card.answer_clip = None;
        }
        card.prompt_mime = card
            .prompt_photo
            .as_deref()
            .and_then(|id| types.get(id))
            .cloned();
        card.answer_mime = card
            .answer_photo
            .as_deref()
            .and_then(|id| types.get(id))
            .cloned();
    }
    if pack
        .topics
        .iter()
        .chain(&pack.warmup.topics)
        .flat_map(|topic| &topic.questions)
        .any(|card| {
            [
                (card.prompt_clip, &card.prompt_mime),
                (card.answer_clip, &card.answer_mime),
            ]
            .into_iter()
            .any(|(clip, mime)| {
                clip.is_some_and(|value| {
                    !value.valid() || mime.as_deref().is_none_or(assets::is_picture)
                })
            }) || card.cutoff_ms.is_some_and(|ms| {
                ms == 0
                    || ms > 24 * 60 * 60 * 1000
                    || card.prompt_mime.as_deref().is_none_or(assets::is_picture)
            })
        })
    {
        return Err(invalid());
    }
    for (staging, media) in staged {
        assets::install(staging, &media, folder, check)?;
    }
    Ok(pack)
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

fn read(
    bytes: &[u8],
    notify: &mut impl FnMut(u8, Option<ImportTopic<'_>>) -> Result<(), ApiError>,
) -> Result<Manifest, ApiError> {
    let manifest: Manifest = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    let pack = &manifest.pack;
    let mut ids = HashSet::new();
    if manifest.format_version != 1
        || !(1..=20).contains(&pack.rounds.len())
        || !crate::pack::QUESTION_RANGE.contains(&pack.questions_per_topic)
        || !crate::pack::TOPIC_RANGE.contains(&pack.topics_per_round)
        || pack.title.chars().count() > 120
        || !pack.warmup.valid(&pack.topics, &pack.rounds)
        || pack.topics.len() > 200
        || pack.rounds.len() + pack.hidden_rounds.len() > 20
        || !pack
            .rounds
            .iter()
            .chain(&pack.hidden_rounds)
            .all(|id| ids.insert(*id))
    {
        return Err(invalid());
    }
    let mut cursor_found = pack.cursor.is_none();
    let mut pool_slots = HashSet::new();
    let mut round_slots = HashSet::new();
    let count = pack.topics.len() + pack.warmup.topics.len();
    for (index, topic) in pack.topics.iter().chain(&pack.warmup.topics).enumerate() {
        notify(
            (35 + index * 29 / count) as u8,
            Some((&topic.name, index + 1, count)),
        )?;
        if topic.quiz_count == 1
            || topic.quiz_count > 100
            || !ids.insert(topic.id)
            || topic.name.chars().count() > 120
            || topic.questions.len() > 100
            || topic.pool_slot.is_some_and(|slot| {
                slot >= 200
                    || (!topic
                        .round_id
                        .is_some_and(|id| pack.hidden_rounds.contains(&id))
                        && !pool_slots.insert(slot))
            })
            || topic.round_slot.is_some_and(|slot| {
                slot >= 200
                    || topic
                        .round_id
                        .is_some_and(|id| !round_slots.insert((id, slot)))
            })
            || topic
                .round_id
                .is_some_and(|id| !pack.rounds.contains(&id) && !pack.hidden_rounds.contains(&id))
        {
            return Err(invalid());
        }
        let mut positions = HashSet::new();
        for question in &topic.questions {
            if !ids.insert(question.id)
                || question.quiz.as_ref().is_some_and(|quiz| !quiz.valid())
                || question.prompt.chars().count() > 4000
                || question.answer.chars().count() > 4000
                || question.prompt_explanation.chars().count() > 4000
                || question.explanation.chars().count() > 4000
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::{Difficulty, Question, Topic};
    use uuid::Uuid;

    #[tokio::test]
    async fn stalled_download_releases_its_slot_without_polling_the_body() {
        let file = tempfile::tempfile().unwrap();
        file.set_len(1024 * 1024).unwrap();
        let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
        let permit = slots.clone().try_acquire_owned().unwrap();
        let _body = stream_download(
            tokio::fs::File::from_std(file),
            permit,
            std::time::Duration::from_millis(30),
            std::time::Duration::from_secs(2),
        );
        assert!(slots.try_acquire().is_err());
        assert!(
            tokio::time::timeout(std::time::Duration::from_secs(1), slots.acquire())
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn cancelled_upload_releases_the_stream() {
        let folder = tempfile::tempdir().unwrap();
        let never = futures_util::stream::pending::<Result<axum::body::Bytes, std::io::Error>>();
        let result = tokio::time::timeout(
            std::time::Duration::from_millis(20),
            receive(Body::from_stream(never), folder.path()),
        )
        .await;
        assert!(result.is_err());
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[test]
    fn import_legacy_avif_discards_video_only_settings() {
        let data = &b"\0\0\0\x10ftypavif\0\0\0\0"[..];
        let mut media =
            assets::copy_and_hash(data, std::io::sink(), assets::PHOTO_LIMIT, &|| Ok(())).unwrap();
        media.mime = "video/mp4".into();
        let mut pack = Draft::new("AVIF".into());
        let topic = serde_json::json!({
            "id": Uuid::new_v4(), "roundId": pack.rounds[0], "name": "Фото",
            "questions": [{
                "id": Uuid::new_v4(), "difficulty": "easy", "prompt": "", "answer": "",
                "promptPhoto": media.id, "answerPhoto": media.id,
                "promptMime": media.mime, "answerMime": media.mime, "cutoffMs": 900,
                "answerClip": {"startMs": 900}
            }]
        });
        pack.topics.push(serde_json::from_value(topic).unwrap());
        let mut writer = ZipWriter::new(tempfile::tempfile().unwrap());
        writer
            .start_file(format!("media/{}", media.id), SimpleFileOptions::default())
            .unwrap();
        writer.write_all(data).unwrap();
        writer
            .start_file("manifest.json", SimpleFileOptions::default())
            .unwrap();
        serde_json::to_writer(
            &mut writer,
            &Manifest {
                format_version: 1,
                draft: true,
                pack,
                media: vec![media],
            },
        )
        .unwrap();
        let folder = tempfile::tempdir().unwrap();
        let result = decode_with_progress(
            writer.finish().unwrap(),
            folder.path(),
            false,
            &|| Ok(()),
            |_, _| Ok(()),
        )
        .unwrap();
        let card = &result.topics[0].questions[0];
        assert_eq!(card.prompt_mime.as_deref(), Some("image/avif"));
        assert_eq!(card.answer_mime.as_deref(), Some("image/avif"));
        assert!(card.cutoff_ms.is_none() && card.answer_clip.is_none());
    }

    #[test]
    fn adaptive_zip_preserves_avif_and_skips_unprofitable_compression() {
        let check = || Ok(());
        for padded in [false, true] {
            let mut data = b"\0\0\0\x10ftypavif\0\0\0\0".to_vec();
            if padded {
                data.extend_from_slice(&300_000u32.to_be_bytes());
                data.extend_from_slice(b"free");
                data.resize(data.len() + 299_992, 0);
            }
            let mut source = tempfile::tempfile().unwrap();
            let media =
                assets::copy_and_hash(&data[..], &mut source, assets::PHOTO_LIMIT, &check).unwrap();
            assert_eq!(media.mime, "image/avif");
            source.rewind().unwrap();
            let mut writer = ZipWriter::new(tempfile::tempfile().unwrap());
            write_media(
                &mut writer,
                &mut source,
                &media,
                assets::PHOTO_LIMIT,
                true,
                &check,
            )
            .unwrap();
            let mut archive = writer.finish_into_readable().unwrap();
            let mut entry = archive.by_index(0).unwrap();
            assert_eq!(entry.compressed_size() < entry.size(), padded);
            assert!(entry.compressed_size() <= entry.size());
            let mut restored = Vec::new();
            entry.read_to_end(&mut restored).unwrap();
            assert_eq!(restored, data);
        }
    }

    #[test]
    fn zip_stores_shared_media_once_and_restores_playback_metadata() {
        let folder = tempfile::tempdir().unwrap();
        // Five seconds of silence in an unsigned 8-bit PCM WAV at 8 kHz.
        let header = b"RIFF\x64\x9c\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data\x40\x9c\0\0";
        let mut audio = header.to_vec();
        audio.resize(header.len() + 40_000, 128);
        let mut staging = tempfile::NamedTempFile::new_in(folder.path()).unwrap();
        let check = || Ok(());
        let asset = assets::copy_and_hash(
            &audio[..],
            staging.as_file_mut(),
            assets::MEDIA_LIMIT,
            &check,
        )
        .unwrap();
        assets::install(staging, &asset, folder.path(), &check).unwrap();

        let mut draft = Draft::new("Медиа".into());
        draft.topics_per_round = 6;
        draft.questions_per_topic = 7;
        draft.topics.push(Topic {
            quiz_count: 0,
            hidden: false,
            single_answer: false,
            favorite: true,
            double_points: true,
            id: Uuid::new_v4(),
            round_id: Some(draft.rounds[0]),
            round_slot: Some(0),
            pool_slot: None,
            name: "Музыка".into(),
            questions: vec![Question {
                quiz: None,
                id: Uuid::new_v4(),
                difficulty: Difficulty::Easy,
                slot: Some(0),
                prompt: "Что звучит?".into(),
                answer: String::new(),
                prompt_explanation: String::new(),
                explanation: String::new(),
                prompt_photo: Some(asset.id.clone()),
                answer_photo: Some(asset.id.clone()),
                prompt_mime: Some(asset.mime.clone()),
                answer_mime: Some(asset.mime.clone()),
                prompt_clip: None,
                answer_clip: None,
                cutoff_ms: Some(800),
            }],
        });
        let questions = &mut draft.topics[0].questions;
        let mut overlapping = questions[0].clone();
        overlapping.id = Uuid::new_v4();
        overlapping.prompt_explanation = "К вопросу".into();
        overlapping.explanation = "Первая строка\nВторая строка".into();
        overlapping.slot = Some(1);
        overlapping.cutoff_ms = None;
        overlapping.prompt_clip = Some(crate::pack::MediaClip {
            start_ms: 200,
            end_ms: Some(1400),
        });
        overlapping.answer_clip = Some(crate::pack::MediaClip {
            start_ms: 900,
            end_ms: Some(3800),
        });
        questions.push(overlapping);
        let mut file = encode(draft, folder.path(), &check).unwrap();
        let ends = file_ends(&file).unwrap();
        assert_eq!(ends.len(), 2);
        assert!(ends[0] < ends[1] && ends[1] < file.metadata().unwrap().len());
        {
            let mut archive = ZipArchive::new(&mut file).unwrap();
            assert_eq!(archive.len(), 2);
            let attachment = archive.by_name(&format!("media/{}", asset.id)).unwrap();
            assert_eq!(attachment.compression(), CompressionMethod::Deflated);
            assert!(attachment.compressed_size() < audio.len() as u64 / 10);
        }
        let imported = tempfile::tempdir().unwrap();
        let result =
            decode_with_progress(file, imported.path(), false, &check, |_, _| Ok(())).unwrap();
        assert_eq!(result.topics_per_round, 6);
        assert_eq!(result.questions_per_topic, 7);
        assert!(result.topics[0].double_points);
        assert!(result.topics[0].favorite);
        let card = &result.topics[0].questions[0];
        assert_eq!(card.cutoff_ms, Some(800));
        assert_eq!(card.clip(true).start_ms, 800);
        let other = &result.topics[0].questions[1];
        assert!(card.prompt_explanation.is_empty());
        assert_eq!(other.prompt_explanation, "К вопросу");
        assert!(card.explanation.is_empty());
        assert_eq!(other.explanation, "Первая строка\nВторая строка");
        assert_eq!(
            (other.clip(false).start_ms, other.clip(false).end_ms),
            (200, Some(1400))
        );
        assert_eq!(
            (other.clip(true).start_ms, other.clip(true).end_ms),
            (900, Some(3800))
        );
        assert_eq!(card.prompt_photo, card.answer_photo);
        assert_eq!(card.prompt_mime.as_deref(), Some("audio/wav"));
        assert_eq!(
            assets::inspect(imported.path(), &asset.id, &check)
                .unwrap()
                .bytes,
            audio.len()
        );
    }
}
