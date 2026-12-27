use crate::{
    assets::{self, Media},
    diagnostics::Operation,
    lobby::ApiError,
    media_compaction::{Quality, Variant, Variants},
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

pub async fn receive_tracked(
    body: Body,
    folder: &Path,
    operation: Option<&Operation>,
) -> Result<File, ApiError> {
    receive_limited(body, folder, UPLOAD_LIMIT, operation).await
}

pub async fn receive_limited(
    body: Body,
    folder: &Path,
    limit: usize,
    operation: Option<&Operation>,
) -> Result<File, ApiError> {
    if let Some(op) = operation {
        op.stage("receiving", serde_json::json!({}));
    }
    tokio::time::timeout(UPLOAD_TOTAL, receive_stream(body, folder, limit, operation))
        .await
        .map_err(|_| upload_timeout())?
}

async fn receive_stream(
    body: Body,
    folder: &Path,
    limit: usize,
    operation: Option<&Operation>,
) -> Result<File, ApiError> {
    let folder = folder.to_owned();
    let file = tokio::task::spawn_blocking(move || tempfile::tempfile_in(folder))
        .await
        .map_err(|_| storage())?
        .map_err(|_| storage())?;
    let mut file = BufWriter::with_capacity(256 * 1024, tokio::fs::File::from_std(file));
    let mut stream = body.into_data_stream();
    let mut size = 0usize;
    let mut reported = 0usize;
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
        if let Some(op) = operation {
            let details = serde_json::json!({"bytes":size});
            if size - reported >= 16 * 1024 * 1024 {
                op.stage("receiving", details);
                reported = size;
            } else {
                op.checkpoint("receiving", details);
            }
        }
    }
    file.flush().await.map_err(|_| storage())?;
    file.rewind().await.map_err(|_| storage())?;
    if let Some(op) = operation {
        op.stage("received", serde_json::json!({"bytes":size}));
    }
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
    operation: Operation,
) -> Result<Response, ApiError> {
    let mut file = tokio::fs::File::from_std(file);
    file.rewind().await.map_err(|_| storage())?;
    let body = stream_download(
        file,
        permit,
        DOWNLOAD_IDLE,
        DOWNLOAD_TOTAL,
        Some((operation, size)),
    );
    Ok((download_headers(size, filename), body).into_response())
}

fn stream_download(
    file: tokio::fs::File,
    permit: tokio::sync::OwnedSemaphorePermit,
    idle: std::time::Duration,
    total: std::time::Duration,
    operation: Option<(Operation, u64)>,
) -> Body {
    let (sender, receiver) = tokio::sync::mpsc::channel(2);
    tokio::spawn(async move {
        let _permit = permit;
        let mut reader = ReaderStream::with_capacity(file, 64 * 1024);
        let deadline = tokio::time::Instant::now() + total;
        if let Some((op, size)) = &operation {
            op.stage(
                "sending_archive",
                serde_json::json!({"bytes":0,"total":size}),
            );
        }
        let mut sent = 0u64;
        let mut reported = 0u64;
        let outcome = loop {
            if operation.as_ref().is_some_and(|(_, total)| sent == *total) {
                break "finished";
            }
            let read_until = deadline.min(tokio::time::Instant::now() + idle);
            let chunk = tokio::select! {
                _ = sender.closed() => break "client_disconnected",
                result = tokio::time::timeout_at(read_until, reader.next()) => match result {
                    Ok(Some(Ok(chunk))) => chunk,
                    Ok(Some(Err(error))) => {
                        let _ = tokio::time::timeout_at(read_until, sender.send(Err(error))).await;
                        break "read_error";
                    }
                    Ok(None) => break if operation.is_some() { "truncated" } else { "finished" },
                    Err(_) => break "read_timeout",
                }
            };
            let write_until = deadline.min(tokio::time::Instant::now() + idle);
            let size = chunk.len() as u64;
            match tokio::time::timeout_at(write_until, sender.send(Ok(chunk))).await {
                Ok(Ok(())) => sent += size,
                Ok(Err(_)) => break "client_disconnected",
                Err(_) => break "write_timeout",
            }
            if sent - reported >= 32 * 1024 * 1024 {
                if let Some((op, size)) = &operation {
                    op.stage(
                        "sending_archive",
                        serde_json::json!({"bytes":sent,"total":size}),
                    );
                }
                reported = sent;
            }
        };
        if let Some((op, size)) = &operation {
            op.stage(
                "archive_transfer_ended",
                serde_json::json!({"bytes":sent,"total":size,"outcome":outcome}),
            );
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

#[cfg(test)]
pub fn encode(
    pack: Draft,
    folder: &Path,
    check: &dyn Fn() -> Result<(), ApiError>,
) -> Result<File, ApiError> {
    encode_mode(
        pack,
        folder,
        ExportMode::Auto,
        Quality::Compact,
        check,
        None,
        None,
    )
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportMode {
    #[default]
    Auto,
    Draft,
    Game,
}

pub fn incomplete() -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "PACK_INCOMPLETE")
}

pub fn encode_mode(
    mut pack: Draft,
    folder: &Path,
    mode: ExportMode,
    quality: Quality,
    check: &dyn Fn() -> Result<(), ApiError>,
    operation: Option<&Operation>,
    variants: Option<&Variants>,
) -> Result<File, ApiError> {
    // The editor keeps the full draft. A playable ZIP only needs visible topics.
    let draft = match mode {
        ExportMode::Draft => true,
        ExportMode::Game => {
            pack = pack.game_copy().ok_or_else(incomplete)?;
            false
        }
        ExportMode::Auto => !pack.ready(),
    };
    if !draft && matches!(mode, ExportMode::Auto) {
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
    // Queue uncached attachments with the largest potential impact first.
    ids.sort_by_cached_key(|id| {
        let size = std::fs::metadata(folder.join(id)).map_or(0, |meta| meta.len());
        (std::cmp::Reverse(size), id.clone())
    });
    let mut photos = Vec::new();
    let mut replacements = HashMap::new();
    let mut written = HashSet::new();
    let mut bytes = 0;
    let mut writer = ZipWriter::new(tempfile::tempfile_in(folder).map_err(|_| storage())?);
    let timed_ids = pack.timed_photo_ids();
    let total = ids.len();
    let mut variants_used = 0;
    if let Some(op) = operation {
        op.stage(
            "encoding_media",
            serde_json::json!({"files":0,"total":total}),
        );
    }
    for (index, id) in ids.into_iter().enumerate() {
        if let Some(op) = operation {
            let details =
                serde_json::json!({"file":index+1,"total":total,"bytes":bytes,"assetId":id});
            if index % 25 == 0 {
                op.stage("encoding_media", details);
            } else {
                op.checkpoint("encoding_media", details);
            }
        }
        check()?;
        let original = assets::open(folder, &id)?;
        let mime = assets::media_type(folder, &id)?;
        let size = original.metadata().map_err(|_| storage())?.len();
        let compact = if !matches!(mode, ExportMode::Draft) {
            variants.and_then(|cache| {
                let use_compact =
                    matches!(quality, Quality::Compact) && !timed_ids.contains(id.as_str());
                let variant = if use_compact {
                    let prepared = cache.get(&id, Variant::Compact, check);
                    if let (None, Some(op)) = (&prepared, operation) {
                        cache.schedule(&id, Variant::Compact, op);
                    }
                    prepared
                } else {
                    None
                }
                .or_else(|| {
                    if mime != "video/mp4" {
                        return None;
                    }
                    let prepared = cache.get(&id, Variant::Faststart, check);
                    if let (None, Some(op)) = (&prepared, operation) {
                        cache.schedule(&id, Variant::Faststart, op);
                    }
                    prepared
                });
                variant.filter(|(media, _)| media.bytes <= UNPACKED_LIMIT - bytes)
            })
        } else {
            None
        };
        // Validate the source even when ZIP will contain a previously prepared rendition.
        if compact.is_some() && assets::inspect_cached(folder, &id, check)?.id != id {
            return Err(ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "MEDIA_CORRUPT",
            ));
        }
        variants_used += usize::from(compact.is_some());
        let (photo, mut source) = compact.unwrap_or_else(|| {
            (
                Media {
                    id: id.clone(),
                    mime: mime.to_owned(),
                    bytes: size as usize,
                },
                original,
            )
        });
        if photo.id != id || photo.mime == "image/avif" {
            replacements.insert(id, (photo.id.clone(), photo.mime.clone()));
        }
        if !written.insert(photo.id.clone()) {
            continue;
        }
        write_media(
            &mut writer,
            &mut source,
            &photo,
            UNPACKED_LIMIT - bytes,
            false,
            check,
        )?;
        bytes += photo.bytes;
        photos.push(photo);
    }
    for card in pack
        .topics
        .iter_mut()
        .chain(&mut pack.warmup.topics)
        .chain(&mut pack.final_topic)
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
    if let Some(op) = operation {
        op.stage(
            "writing_manifest",
            serde_json::json!({"files":total,"bytes":bytes,"variantsUsed":variants_used}),
        );
    }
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

#[cfg(test)]
pub fn decode_with_progress(
    file: File,
    folder: &Path,
    play: bool,
    check: &dyn Fn() -> Result<(), ApiError>,
    notify: impl FnMut(u8, Option<ImportTopic<'_>>) -> Result<(), ApiError>,
) -> Result<Draft, ApiError> {
    decode_traced(file, folder, play, check, notify, None)
}

pub fn decode_traced(
    file: File,
    folder: &Path,
    play: bool,
    check: &dyn Fn() -> Result<(), ApiError>,
    mut notify: impl FnMut(u8, Option<ImportTopic<'_>>) -> Result<(), ApiError>,
    operation: Option<&Operation>,
) -> Result<Draft, ApiError> {
    if let Some(op) = operation {
        op.stage("reading_manifest", serde_json::json!({}));
    }
    let mut archive = ZipArchive::new(file).map_err(|_| invalid())?;
    let body = entry(&mut archive, "manifest.json", MANIFEST_LIMIT)?;
    let mut previous = 0;
    let manifest = read(&body, &mut |percent, topic| {
        if let Some(op) = operation {
            let details = serde_json::json!({"percent":percent,"topics":topic.map(|(_, done, total)| (done,total))});
            if percent >= previous + 5 {
                op.stage("validating_topics", details);
                previous = percent;
            } else {
                op.checkpoint("validating_topics", details);
            }
        }
        notify(percent, topic)
    })?;
    if !play && !manifest.pack.favorites_fit() {
        return Err(invalid());
    }
    if archive.len() != manifest.media.len() + 1 {
        return Err(invalid());
    }
    let mut declared = HashSet::new();
    let required = manifest.pack.photo_ids();
    let game = if play {
        Some(manifest.pack.clone().game_copy().ok_or_else(incomplete)?)
    } else {
        None
    };
    let game_assets = game.as_ref().map(Draft::photo_ids);
    let mut unpacked = body.len();
    let mut staged = Vec::new();
    let mut types = std::collections::HashMap::new();
    let mut legacy_images = HashSet::new();
    let mut reused = 0;
    let mut skipped = 0;
    notify(65, None)?;
    for (index, media) in manifest.media.iter().enumerate() {
        let percent = (65 + index * 28 / manifest.media.len()) as u8;
        if let Some(op) = operation {
            let details = serde_json::json!({"percent":percent,"file":index+1,"total":manifest.media.len(),
                "bytesAccounted":unpacked - body.len(), "fileBytes":media.bytes,"reused":reused,"skipped":skipped});
            if percent != previous {
                op.stage("validating_media", details);
                previous = percent;
            } else {
                op.checkpoint("validating_media", details);
            }
        }
        if index > 0 {
            notify(percent, None)?;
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
        if file.size() != media.bytes as u64 {
            return Err(invalid());
        }
        if game_assets
            .as_ref()
            .is_some_and(|ids| !ids.contains(media.id.as_str()))
        {
            skipped += 1;
            unpacked += media.bytes;
            continue;
        }
        // Legacy exports grouped EBML as WebM and all ftyp containers as MP4.
        let matches_declaration = |actual: &Media| {
            actual.id == media.id
                && actual.bytes == media.bytes
                && (actual.mime == media.mime
                    || (actual.mime == "image/avif" && media.mime == "video/mp4")
                    || (actual.mime == assets::MATROSKA_MIME && media.mime == "video/webm"))
        };
        let existing = assets::inspect_cached(folder, &media.id, check)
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
        reused += usize::from(existing);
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
    let mut pack = game.unwrap_or(manifest.pack);
    for card in pack
        .topics
        .iter_mut()
        .chain(&mut pack.warmup.topics)
        .chain(&mut pack.final_topic)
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
        .chain(&pack.final_topic)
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
    notify(93, None)?;
    if let Some(op) = operation {
        op.stage(
            "installing_media",
            serde_json::json!({"new":staged.len(),"reused":reused,"skipped":skipped}),
        );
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
    if pack
        .final_config
        .hints
        .iter()
        .any(|s| s.chars().count() > 300)
        || manifest.format_version != 1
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
    let mut final_found = false;
    let mut cursor_found = pack.cursor.is_none();
    let mut pool_slots = HashSet::new();
    let mut round_slots = HashSet::new();
    if pack.final_topic.as_ref().is_some_and(|t| {
        t.name != "Финал"
            || t.hidden
            || t.round_id.is_some()
            || t.quiz_count != 0
            || t.pool_slot.is_some()
            || t.round_slot.is_some()
            || t.questions.len() > 1
            || t.questions.iter().any(|q| q.final_hints.is_none())
    }) {
        return Err(invalid());
    }
    let count =
        pack.topics.len() + pack.warmup.topics.len() + usize::from(pack.final_topic.is_some());
    for (index, topic) in pack
        .topics
        .iter()
        .chain(&pack.warmup.topics)
        .chain(&pack.final_topic)
        .enumerate()
    {
        notify(
            (35 + index * 29 / count) as u8,
            Some((&topic.name, index + 1, count)),
        )?;
        if topic.quiz_count == 1
            || topic.quiz_count > 100
            || !ids.insert(topic.id)
            || topic.name.chars().count() > 120
            || (topic.favorite && topic.exclude_from_rounds)
            || topic
                .questions
                .iter()
                .filter(|q| q.final_hints.is_none())
                .count()
                > 100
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
        let mut dedicated = false;
        for question in &topic.questions {
            if let Some(hints) = &question.final_hints
                && (std::mem::replace(&mut dedicated, true)
                    || question.special_final
                    || question.quiz.is_some()
                    || question.slot.is_some()
                    || question.difficulty != crate::pack::Difficulty::Hard
                    || hints.iter().any(|h| h.chars().count() > 300))
            {
                return Err(invalid());
            }
            if question.special_final
                && (std::mem::replace(&mut final_found, true)
                    || index >= pack.topics.len()
                    || question.difficulty != crate::pack::Difficulty::Hard)
            {
                return Err(invalid());
            }
            if !ids.insert(question.id)
                || question.quiz.as_ref().is_some_and(|quiz| !quiz.valid())
                || question.prompt.chars().count() > 4000
                || question.answer.chars().count() > 4000
                || question.prompt_explanation.chars().count() > 4000
                || question.explanation.chars().count() > 4000
                || !question.text_styles.valid(question)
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
            None,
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
            receive_tracked(Body::from_stream(never), folder.path(), None),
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

    #[tokio::test]
    async fn cached_rendition_cannot_hide_a_corrupted_original() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("variants");
        let check = || Ok(());
        let source = b"GIF89aoriginal";
        let prepared = b"GIF89aother";
        let original =
            assets::copy_and_hash(&source[..], std::io::sink(), assets::PHOTO_LIMIT, &check)
                .unwrap();
        let variant =
            assets::copy_and_hash(&prepared[..], std::io::sink(), assets::PHOTO_LIMIT, &check)
                .unwrap();
        let path = folder.path().join(&original.id);
        std::fs::write(&path, source).unwrap();
        let cached = root.join(format!("compact-{}", original.id));
        std::fs::create_dir_all(&cached).unwrap();
        std::fs::write(cached.join("media"), prepared).unwrap();
        serde_json::to_writer(File::create(cached.join("meta.json")).unwrap(), &variant).unwrap();
        // Reconstruct the cache from disk, as at startup.
        let cache = Variants::new(root, folder.path().to_owned());
        let mut input = tempfile::tempfile().unwrap();
        input
            .write_all(include_bytes!("../web/tests/fixtures/mobile-round.zip"))
            .unwrap();
        let mut draft =
            decode_with_progress(input, folder.path(), false, &check, |_, _| Ok(())).unwrap();
        draft.topics[0].questions[0].prompt_photo = Some(original.id);
        let encode = || {
            encode_mode(
                draft.clone(),
                folder.path(),
                ExportMode::Game,
                Quality::Compact,
                &check,
                None,
                Some(&cache),
            )
        };
        let file = encode().unwrap();
        let mut zip = ZipArchive::new(file).unwrap();
        assert!(zip.by_name(&format!("media/{}", variant.id)).is_ok());
        std::fs::write(path, b"GIF89aoriginaL").unwrap();
        let failure = encode().unwrap_err().into_response();
        assert_eq!(failure.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            failure.extensions().get::<&'static str>(),
            Some(&"MEDIA_CORRUPT")
        );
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
            exclude_from_rounds: false,
            double_points: true,
            id: Uuid::new_v4(),
            round_id: Some(draft.rounds[0]),
            round_slot: Some(0),
            pool_slot: None,
            name: "Музыка".into(),
            questions: vec![Question {
                single_answer: false,
                special_final: false,
                final_hints: None,
                quiz: None,
                id: Uuid::new_v4(),
                difficulty: Difficulty::Easy,
                slot: Some(0),
                prompt: "Что звучит?".into(),
                answer: String::new(),
                prompt_explanation: String::new(),
                text_styles: Default::default(),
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
        let mut dedicated = questions[1].clone();
        dedicated.slot = None;
        dedicated.difficulty = Difficulty::Hard;
        dedicated.id = Uuid::new_v4();
        dedicated.final_hints = Some(["1".into(), "2".into(), "3".into()]);
        questions.push(dedicated.clone());
        dedicated.id = Uuid::new_v4();
        draft.final_topic = Some(Topic {
            id: Uuid::new_v4(),
            name: "Финал".into(),
            round_id: None,
            round_slot: None,
            favorite: false,
            double_points: false,
            questions: vec![dedicated],
            ..draft.topics[0].clone()
        });
        draft.final_config.source = crate::pack::FinalSource::Pack;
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
        assert!(result.final_config.source == crate::pack::FinalSource::Pack);
        let final_card = &result.final_topic.as_ref().unwrap().questions[0];
        assert_eq!(final_card.final_hints.as_ref().unwrap()[2], "3");
        assert_eq!(final_card.prompt_photo.as_ref(), Some(&asset.id));
        assert!(result.topics[0].questions[2].final_hints.is_some());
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
