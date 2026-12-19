use crate::{
    assets::{self, Media},
    diagnostics::Operation,
    lobby::ApiError,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    ffi::OsStr,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

const CACHE_BYTES: u64 = 256 * 1024 * 1024;
const CACHE_FILES: usize = 256;

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    Original,
    #[default]
    Compact,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Variant {
    Compact,
    Faststart,
}

impl Variant {
    fn label(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Faststart => "faststart",
        }
    }
    fn key(self, source: &str) -> String {
        format!("{}-{source}", self.label())
    }
}

struct Candidate {
    source: String,
    variant: Variant,
    operation: Operation,
}

pub struct Variants {
    root: PathBuf,
    queue: mpsc::Sender<Candidate>,
    attempted: Arc<Mutex<Attempts>>,
    cancelled: CancellationToken,
}

// None marks queued or running work. Completed lookups are throttled.
type Attempts = HashMap<(String, Variant), Option<Instant>>;

impl Variants {
    pub fn new(root: PathBuf, photos: PathBuf) -> Self {
        let (queue, mut receiver) = mpsc::channel::<Candidate>(1024);
        let cache = root.clone();
        let attempted = Arc::new(Mutex::new(Attempts::new()));
        let worker_attempts = attempted.clone();
        let cancelled = CancellationToken::new();
        let worker_cancel = cancelled.clone();
        tokio::spawn(async move {
            while let Some(job) = tokio::select! {
                biased;
                _ = worker_cancel.cancelled() => None,
                job = receiver.recv() => job,
            } {
                let cache = cache.clone();
                let photos = photos.clone();
                let cancelled = worker_cancel.clone();
                let key = (job.source.clone(), job.variant);
                // A single worker bounds CPU and disk use, independently of ZIP requests.
                let ready = tokio::task::spawn_blocking(move || {
                    prepare_variant(&cache, &photos, job, &cancelled)
                })
                .await
                .unwrap_or(false);
                let mut attempts = worker_attempts.lock().unwrap();
                attempts.insert(
                    key,
                    Some(Instant::now() + Duration::from_secs(if ready { 300 } else { 120 })),
                );
            }
        });
        Self {
            root,
            queue,
            attempted,
            cancelled,
        }
    }

    pub fn schedule(&self, source: &str, variant: Variant, operation: &Operation) {
        if !assets::valid_id(source) || self.queue.capacity() == 0 {
            return;
        }
        let key = (source.to_owned(), variant);
        let mut attempted = self.attempted.lock().unwrap();
        let now = Instant::now();
        if attempted
            .get(&key)
            .is_some_and(|retry| retry.is_none_or(|at| at > now))
        {
            return;
        }
        if attempted.len() >= 8192 {
            attempted.retain(|_, retry| retry.is_none_or(|at| at > now));
        }
        if attempted.len() < 8192
            && self
                .queue
                .try_send(Candidate {
                    source: source.to_owned(),
                    variant,
                    operation: operation.clone(),
                })
                .is_ok()
        {
            attempted.insert(key, None);
        }
    }

    pub fn get(
        &self,
        source: &str,
        variant: Variant,
        check: &dyn Fn() -> Result<(), ApiError>,
    ) -> Option<(Media, File)> {
        let dir = self.root.join(variant.key(source));
        open_variant(&dir, check)
    }
}

impl Drop for Variants {
    fn drop(&mut self) {
        self.cancelled.cancel();
    }
}

fn open_variant(dir: &Path, check: &dyn Fn() -> Result<(), ApiError>) -> Option<(Media, File)> {
    let media: Media =
        serde_json::from_reader(File::open(dir.join("meta.json")).ok()?.take(4096)).ok()?;
    let mut file = File::open(dir.join("media")).ok()?;
    let actual =
        assets::copy_and_hash(&mut file, std::io::sink(), assets::MEDIA_LIMIT, check).ok()?;
    if actual != media {
        return None;
    }
    file.rewind().ok()?;
    Some((media, file))
}

fn prepare_variant(
    root: &Path,
    photos: &Path,
    job: Candidate,
    cancelled: &CancellationToken,
) -> bool {
    let target = root.join(job.variant.key(&job.source));
    let source = photos.join(&job.source);
    let check = || {
        if cancelled.is_cancelled() {
            Err(ApiError::new(
                axum::http::StatusCode::SERVICE_UNAVAILABLE,
                "SERVER_STOPPING",
            ))
        } else {
            Ok(())
        }
    };
    // The single worker owns cache publication, eviction and repair.
    if target.is_dir() {
        if open_variant(&target, &check).is_some() {
            return true;
        }
        if check().is_err() || fs::remove_dir_all(&target).is_err() {
            return false;
        }
    }
    let Ok(mime) = assets::media_type(photos, &job.source) else {
        return false;
    };
    let Ok(meta) = fs::metadata(&source) else {
        return false;
    };
    if (job.variant == Variant::Faststart && (mime != "video/mp4" || !needs_faststart(&source)))
        || (job.variant == Variant::Compact
            && (!matches!(mime, "image/jpeg" | "image/png" | "audio/wav" | "video/mp4")
                || !(32 * 1024..=64 * 1024 * 1024).contains(&meta.len())))
    {
        return false;
    }
    let Ok(original) = assets::inspect_cached(photos, &job.source, &check) else {
        return false;
    };
    if original.id != job.source {
        job.operation.background(
            "media.variant_rejected",
            serde_json::json!({"assetId":job.source,"reason":"source_hash"}),
        );
        return false;
    }
    job.operation.background("media.variant_started", serde_json::json!({"assetId":job.source,"variant":job.variant.label(),"bytes":original.bytes}));
    let result = (|| {
        let mut variant = match job.variant {
            Variant::Faststart => faststart_file(&source, &check),
            Variant::Compact => smaller_file(&source, mime, meta.len(), &check),
        }?;
        let media =
            assets::copy_and_hash(&mut variant, std::io::sink(), assets::MEDIA_LIMIT, &check)
                .ok()?;
        // A concurrently replaced source cannot publish a rendition under the old hash.
        if assets::inspect_cached(photos, &job.source, &check).ok()? != original {
            return None;
        }
        variant.rewind().ok()?;
        fs::create_dir_all(root).ok()?;
        let staging = tempfile::Builder::new()
            .prefix(".work-")
            .tempdir_in(root)
            .ok()?;
        let copied = assets::copy_and_hash(
            &mut variant,
            File::create(staging.path().join("media")).ok()?,
            assets::MEDIA_LIMIT,
            &check,
        )
        .ok()?;
        if copied != media {
            return None;
        }
        serde_json::to_writer(File::create(staging.path().join("meta.json")).ok()?, &media).ok()?;
        trim_cache(root, media.bytes as u64)?;
        fs::rename(staging.path(), &target).ok()?;
        Some(media)
    })();
    job.operation.background("media.variant_finished", serde_json::json!({
        "assetId":job.source,"variant":job.variant.label(),"saved":result.is_some(),"bytes":result.as_ref().map(|media| media.bytes)
    }));
    result.is_some()
}

fn trim_cache(root: &Path, incoming: u64) -> Option<()> {
    let mut entries: Vec<_> = fs::read_dir(root)
        .ok()?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name();
            let name = name.to_str()?;
            if name.starts_with(".work-")
                && entry.metadata().ok()?.modified().ok()?.elapsed().ok()?
                    > Duration::from_secs(3600)
            {
                let _ = fs::remove_dir_all(entry.path());
                return None;
            }
            let (kind, id) = name.split_once('-')?;
            if !matches!(kind, "compact" | "faststart") || !assets::valid_id(id) {
                return None;
            }
            let media = entry.path().join("media").metadata().ok()?;
            Some((entry.path(), media.len(), media.modified().ok()?))
        })
        .collect();
    let mut sum = entries.iter().map(|(_, size, _)| size).sum::<u64>();
    let mut count = entries.len();
    entries.sort_by_key(|(_, _, time)| *time);
    for (path, size, _) in entries {
        if count < CACHE_FILES && sum + incoming <= CACHE_BYTES {
            break;
        }
        if fs::remove_dir_all(path).is_ok() {
            sum -= size;
            count -= 1;
        }
    }
    (count < CACHE_FILES && sum + incoming <= CACHE_BYTES).then_some(())
}

fn moov_before_data(path: &Path) -> Option<bool> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let mut pos = 0u64;
    while pos.checked_add(8)? <= len {
        file.seek(SeekFrom::Start(pos)).ok()?;
        let mut header = [0; 8];
        file.read_exact(&mut header).ok()?;
        let size = u64::from(u32::from_be_bytes(header[..4].try_into().ok()?));
        let size = match size {
            0 => len - pos,
            1 => {
                let mut extended = [0; 8];
                file.read_exact(&mut extended).ok()?;
                let size = u64::from_be_bytes(extended);
                if size < 16 {
                    return None;
                }
                size
            }
            size => size,
        };
        let next = pos.checked_add(size)?;
        if size < 8 || next > len {
            return None;
        }
        match &header[4..] {
            b"moov" => return Some(true),
            b"mdat" => return Some(false),
            _ => pos = next,
        }
    }
    None
}

fn needs_faststart(source: &Path) -> bool {
    moov_before_data(source) == Some(false)
}

fn faststart_file(source: &Path, check: &dyn Fn() -> Result<(), ApiError>) -> Option<File> {
    let work = tempfile::tempdir().ok()?;
    let output = work.path().join("fast.mp4");
    let mut args: Vec<&OsStr> = ["-nostdin", "-v", "error", "-xerror", "-copyts", "-i"]
        .into_iter()
        .map(OsStr::new)
        .collect();
    args.push(source.as_os_str());
    args.extend(
        [
            "-map",
            "0",
            "-map_metadata",
            "0",
            "-map_chapters",
            "0",
            "-c",
            "copy",
            "-avoid_negative_ts",
            "disabled",
            "-movflags",
            "+faststart",
        ]
        .into_iter()
        .map(OsStr::new),
    );
    args.push(output.as_os_str());
    if !run("ffmpeg", &args, Stdio::null(), check) || moov_before_data(&output) != Some(true) {
        return None;
    }
    let (before, tracks_before) = profile(source, &work.path().join("before.json"), true, check)?;
    let (after, tracks_after) = profile(&output, &work.path().join("after.json"), true, check)?;
    if (before - after).abs() > 0.001 || tracks_before != tracks_after {
        return None;
    }
    let size = source.metadata().ok()?.len();
    let file = File::open(output).ok()?;
    (file.metadata().ok()?.len() <= size + 1024 * 1024).then_some(file)
}

fn run(
    program: &str,
    args: &[&OsStr],
    stdout: Stdio,
    check: &dyn Fn() -> Result<(), ApiError>,
) -> bool {
    if check().is_err() {
        return false;
    }
    let Ok(mut child) = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline && check().is_ok() => {
                std::thread::sleep(Duration::from_millis(25));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

fn profile(
    path: &Path,
    report: &Path,
    exact_timeline: bool,
    check: &dyn Fn() -> Result<(), ApiError>,
) -> Option<(f64, Vec<serde_json::Value>)> {
    let args: Vec<&OsStr> = vec![
        "-v".as_ref(),
        "error".as_ref(),
        "-show_entries".as_ref(),
        if exact_timeline {
            "format=duration,start_time:stream=codec_type,codec_name,width,height,channels,start_time,duration,time_base"
        } else {
            "format=duration:stream=codec_type,width,height,channels"
        }.as_ref(),
        "-of".as_ref(),
        "json".as_ref(),
        path.as_os_str(),
    ];
    if !run("ffprobe", &args, File::create(report).ok()?.into(), check) {
        return None;
    }
    if std::fs::metadata(report).ok()?.len() > 64 * 1024 {
        return None;
    }
    let value: serde_json::Value = serde_json::from_reader(File::open(report).ok()?).ok()?;
    let duration: f64 = value["format"]["duration"].as_str()?.parse().ok()?;
    if !duration.is_finite() || duration <= 0.0 {
        return None;
    }
    let mut streams = value["streams"].as_array()?.clone();
    if exact_timeline {
        streams.push(value["format"]["start_time"].clone());
    }
    Some((duration, streams))
}

// Only try WebP for simple 8-bit RGB(A) PNGs. An immediate IDAT excludes
// APNG control chunks, colour profiles and transparency keys before the pixels.
fn plain_png(source: &Path) -> Option<bool> {
    let mut header = [0; 41];
    File::open(source).ok()?.read_exact(&mut header).ok()?;
    let width = u32::from_be_bytes(header[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(header[20..24].try_into().ok()?);
    Some(
        &header[8..16] == b"\0\0\0\x0dIHDR"
            && header[24] == 8
            && matches!(header[25], 2 | 6)
            && &header[37..41] == b"IDAT"
            && width.checked_mul(height)? <= 16_000_000,
    )
}

pub fn smaller_file(
    source: &Path,
    mime: &str,
    size: u64,
    check: &dyn Fn() -> Result<(), ApiError>,
) -> Option<File> {
    // Small files rarely justify a process launch. Originals remain available for editing.
    if !(32 * 1024..=64 * 1024 * 1024).contains(&size) {
        return None;
    }
    let filename = match mime {
        "image/jpeg" => "compact.jpg",
        "image/png" => "compact.png",
        "audio/wav" => "compact.mp3",
        "video/mp4" => "compact.mp4",
        _ => return None,
    };
    let work = tempfile::tempdir().ok()?;
    let mut output = work.path().join(filename);
    if mime == "image/jpeg" {
        // Rebuild entropy tables without changing pixels, orientation or ICC data.
        if !run(
            "jpegtran",
            &[
                "-copy".as_ref(),
                "all".as_ref(),
                "-optimize".as_ref(),
                source.as_os_str(),
            ],
            File::create(&output).ok()?.into(),
            check,
        ) {
            return None;
        }
    } else if mime == "image/png" {
        let png_ready = run(
            "oxipng",
            &[
                "-o".as_ref(),
                "2".as_ref(),
                "--out".as_ref(),
                output.as_os_str(),
                source.as_os_str(),
            ],
            Stdio::null(),
            check,
        );
        let mut best = png_ready.then_some(output);
        if plain_png(source).unwrap_or(false) {
            let webp = work.path().join("compact.webp");
            if run(
                "cwebp",
                &[
                    "-lossless".as_ref(),
                    "-exact".as_ref(),
                    "-metadata".as_ref(),
                    "all".as_ref(),
                    source.as_os_str(),
                    "-o".as_ref(),
                    webp.as_os_str(),
                ],
                Stdio::null(),
                check,
            ) {
                let previous_size = best
                    .as_ref()
                    .and_then(|p| p.metadata().ok())
                    .map_or(size, |m| m.len());
                if webp.metadata().ok()?.len() < previous_size {
                    best = Some(webp);
                }
            }
        }
        output = best?;
    } else {
        let video = mime == "video/mp4";
        let mut args: Vec<&OsStr> = ["-nostdin", "-v", "error", "-xerror", "-i"]
            .into_iter()
            .map(OsStr::new)
            .collect();
        args.push(source.as_os_str());
        let codec: &[&str] = if video {
            &[
                "-map",
                "0:v",
                "-map",
                "0:a?",
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "22",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                "-movflags",
                "+faststart",
            ]
        } else {
            &["-map", "0:a", "-c:a", "libmp3lame", "-q:a", "3"]
        };
        args.extend(codec.iter().copied().map(OsStr::new));
        args.push(output.as_os_str());
        if !run("ffmpeg", &args, Stdio::null(), check) {
            return None;
        }
        let verify: Vec<&OsStr> = vec![
            "-nostdin".as_ref(),
            "-v".as_ref(),
            "error".as_ref(),
            "-xerror".as_ref(),
            "-i".as_ref(),
            output.as_os_str(),
            "-f".as_ref(),
            "null".as_ref(),
            "-".as_ref(),
        ];
        let (original_time, original_tracks) =
            profile(source, &work.path().join("source.json"), false, check)?;
        let (output_time, output_tracks) =
            profile(&output, &work.path().join("output.json"), false, check)?;
        if original_tracks != output_tracks || (original_time - output_time).abs() > 0.1 {
            return None;
        }
        if !run("ffmpeg", &verify, Stdio::null(), check) {
            return None;
        }
    }
    let compact = File::open(output).ok()?;
    (compact.metadata().ok()?.len() < size).then_some(compact)
}
