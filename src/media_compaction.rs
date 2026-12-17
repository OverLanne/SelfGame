use crate::lobby::ApiError;
use std::{
    ffi::OsStr,
    fs::File,
    io::Read,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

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
    check: &dyn Fn() -> Result<(), ApiError>,
) -> Option<(f64, Vec<serde_json::Value>)> {
    let args: Vec<&OsStr> = vec![
        "-v".as_ref(),
        "error".as_ref(),
        "-show_entries".as_ref(),
        "format=duration:stream=codec_type,width,height,channels".as_ref(),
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
    let streams = value["streams"].as_array()?.clone();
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
            profile(source, &work.path().join("source.json"), check)?;
        let (output_time, output_tracks) =
            profile(&output, &work.path().join("output.json"), check)?;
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
