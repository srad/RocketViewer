use rv_domain::{AppError, DomainResult, VideoDecoder, VideoFrameYuv, VideoTrackInfo};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[inline]
fn bt709_yuv_to_rgba(y: u8, u: u8, v: u8) -> [u8; 4] {
    let y_norm = (y as f32 - 16.0).max(0.0) * 1.164_383;
    let u_val = u as f32 - 128.0;
    let v_val = v as f32 - 128.0;
    let r = (y_norm + 1.792_741 * v_val).round().clamp(0.0, 255.0) as u8;
    let g = (y_norm - 0.213_249 * u_val - 0.532_909 * v_val)
        .round()
        .clamp(0.0, 255.0) as u8;
    let b = (y_norm + 2.112_402 * u_val).round().clamp(0.0, 255.0) as u8;
    [r, g, b, 255]
}

pub fn yuv420p_to_rgba8(frame: &VideoFrameYuv) -> Vec<u8> {
    let w = frame.width as usize;
    let h = frame.height as usize;
    let uv_w = w.div_ceil(2);
    let mut out = vec![0u8; w * h * 4];

    for y in 0..h {
        for x in 0..w {
            let y_val = frame.y_plane.get(y * w + x).copied().unwrap_or(16);
            let uv_idx = (y / 2) * uv_w + (x / 2);
            let u_val = frame.u_plane.get(uv_idx).copied().unwrap_or(128);
            let v_val = frame.v_plane.get(uv_idx).copied().unwrap_or(128);

            let dst = (y * w + x) * 4;
            out[dst..dst + 4].copy_from_slice(&bt709_yuv_to_rgba(y_val, u_val, v_val));
        }
    }
    out
}

pub fn nv12_to_rgba8(width: u32, height: u32, y_plane: &[u8], uv_plane: &[u8]) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let uv_stride = w.div_ceil(2) * 2;
    let mut out = vec![0u8; w * h * 4];

    for y in 0..h {
        for x in 0..w {
            let y_val = y_plane.get(y * w + x).copied().unwrap_or(16);
            let uv_base = (y / 2) * uv_stride + (x / 2) * 2;
            let u_val = uv_plane.get(uv_base).copied().unwrap_or(128);
            let v_val = uv_plane.get(uv_base + 1).copied().unwrap_or(128);

            let dst = (y * w + x) * 4;
            out[dst..dst + 4].copy_from_slice(&bt709_yuv_to_rgba(y_val, u_val, v_val));
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct SyntheticTestVideoDecoder {
    pub track: VideoTrackInfo,
}

impl Default for SyntheticTestVideoDecoder {
    fn default() -> Self {
        Self {
            track: VideoTrackInfo {
                width: 16,
                height: 12,
                fps: 30.0,
                duration_ms: 5_000,
                frame_count: 150,
                codec_name: "h264-synthetic".to_string(),
                has_audio: true,
            },
        }
    }
}

impl VideoDecoder for SyntheticTestVideoDecoder {
    fn name(&self) -> &'static str {
        "synthetic-test-video-decoder"
    }

    fn can_decode_video(&self, path: &Path) -> bool {
        path.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| rv_domain::ImageFormatKind::from_extension(e).is_video())
    }

    fn probe(&self, _path: &Path) -> DomainResult<VideoTrackInfo> {
        Ok(self.track.clone())
    }

    fn decode_frame_at(&self, _path: &Path, timestamp_ms: u64) -> DomainResult<VideoFrameYuv> {
        let w = self.track.width as usize;
        let h = self.track.height as usize;
        let uv_len = w.div_ceil(2) * h.div_ceil(2);
        let luma = (16 + ((timestamp_ms / 40) % 200)) as u8;
        Ok(VideoFrameYuv {
            width: self.track.width,
            height: self.track.height,
            pts_ms: timestamp_ms.min(self.track.duration_ms),
            y_plane: vec![luma; w * h],
            u_plane: vec![128; uv_len],
            v_plane: vec![128; uv_len],
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ProbeCacheKey {
    path: PathBuf,
    mtime_secs: i64,
    mtime_nanos: u32,
    file_size: u64,
}

#[derive(Debug, Default)]
pub struct FfmpegCliVideoDecoder {
    probe_cache: Mutex<HashMap<ProbeCacheKey, VideoTrackInfo>>,
}

impl FfmpegCliVideoDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    fn cache_key(path: &Path) -> ProbeCacheKey {
        let meta = fs::metadata(path).ok();
        let file_size = meta.as_ref().map_or(0, fs::Metadata::len);
        let (mtime_secs, mtime_nanos) = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or((0, 0), |d| (d.as_secs() as i64, d.subsec_nanos()));
        ProbeCacheKey {
            path: path.to_path_buf(),
            mtime_secs,
            mtime_nanos,
            file_size,
        }
    }
}

fn configure_hidden_command(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

fn parse_rational_fps(raw: &str) -> Option<f32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("N/A") {
        return None;
    }
    if let Some((num_s, den_s)) = trimmed.split_once('/') {
        let num: f64 = num_s.parse().ok()?;
        let den: f64 = den_s.parse().ok()?;
        if den > 0.0 && num > 0.0 {
            let val = (num / den) as f32;
            return (val.is_finite() && val > 0.0).then_some(val);
        }
        return None;
    }
    trimmed
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
}

pub fn parse_ffprobe_output(stdout: &str, path: &Path) -> DomainResult<VideoTrackInfo> {
    #[derive(Default)]
    struct StreamBlock {
        codec_type: Option<String>,
        codec_name: Option<String>,
        width: Option<u32>,
        height: Option<u32>,
        avg_frame_rate: Option<f32>,
        r_frame_rate: Option<f32>,
        duration_secs: Option<f64>,
    }

    let mut in_stream = false;
    let mut in_format = false;
    let mut current = StreamBlock::default();
    let mut video_stream: Option<StreamBlock> = None;
    let mut has_audio = false;
    let mut format_duration: Option<f64> = None;

    for raw_line in stdout.lines() {
        let line = raw_line.trim();
        if line == "[STREAM]" {
            in_stream = true;
            in_format = false;
            current = StreamBlock::default();
            continue;
        }
        if line == "[/STREAM]" {
            in_stream = false;
            match current.codec_type.as_deref() {
                Some("video") if video_stream.is_none() => {
                    video_stream = Some(std::mem::take(&mut current));
                }
                Some("audio") => has_audio = true,
                _ => {}
            }
            continue;
        }
        if line == "[FORMAT]" {
            in_format = true;
            in_stream = false;
            continue;
        }
        if line == "[/FORMAT]" {
            in_format = false;
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        if val.is_empty() || val.eq_ignore_ascii_case("N/A") {
            continue;
        }
        if in_stream {
            match key {
                "codec_type" => current.codec_type = Some(val.to_ascii_lowercase()),
                "codec_name" => current.codec_name = Some(val.to_string()),
                "width" => current.width = val.parse().ok(),
                "height" => current.height = val.parse().ok(),
                "avg_frame_rate" => current.avg_frame_rate = parse_rational_fps(val),
                "r_frame_rate" => current.r_frame_rate = parse_rational_fps(val),
                "duration" => {
                    current.duration_secs = val
                        .parse::<f64>()
                        .ok()
                        .filter(|d| d.is_finite() && *d >= 0.0);
                }
                _ => {}
            }
        } else if in_format && key == "duration" {
            format_duration = val
                .parse::<f64>()
                .ok()
                .filter(|d| d.is_finite() && *d >= 0.0);
        }
    }

    let stream = video_stream.ok_or_else(|| AppError::DecodeFailed {
        path: path.to_path_buf(),
        reason: "no video stream found by ffprobe".into(),
    })?;
    let width = stream
        .width
        .filter(|&w| w > 0)
        .ok_or_else(|| AppError::DecodeFailed {
            path: path.to_path_buf(),
            reason: "ffprobe reported invalid video width".into(),
        })?;
    let height = stream
        .height
        .filter(|&h| h > 0)
        .ok_or_else(|| AppError::DecodeFailed {
            path: path.to_path_buf(),
            reason: "ffprobe reported invalid video height".into(),
        })?;
    let fps = stream
        .avg_frame_rate
        .or(stream.r_frame_rate)
        .unwrap_or(30.0);
    let duration_secs = stream.duration_secs.or(format_duration).unwrap_or(0.0);
    let duration_ms = (duration_secs * 1000.0).round() as u64;
    let frame_count = ((duration_secs * fps as f64).round() as u64).max(1);

    Ok(VideoTrackInfo {
        width,
        height,
        fps,
        duration_ms,
        frame_count,
        codec_name: stream.codec_name.unwrap_or_else(|| "unknown".to_string()),
        has_audio,
    })
}

impl VideoDecoder for FfmpegCliVideoDecoder {
    fn name(&self) -> &'static str {
        "ffmpeg-cli-video-decoder"
    }

    fn can_decode_video(&self, path: &Path) -> bool {
        path.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| rv_domain::ImageFormatKind::from_extension(e).is_video())
    }

    fn probe(&self, path: &Path) -> DomainResult<VideoTrackInfo> {
        let key = Self::cache_key(path);
        if let Ok(cache) = self.probe_cache.lock() {
            if let Some(hit) = cache.get(&key) {
                return Ok(hit.clone());
            }
        }

        let mut cmd = Command::new("ffprobe");
        configure_hidden_command(&mut cmd);
        let output = cmd
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_type,codec_name,width,height,avg_frame_rate,r_frame_rate,duration:format=duration",
                "-of",
                "default=noprint_wrappers=0",
            ])
            .arg(path)
            .output()
            .map_err(|e| {
                AppError::UnsupportedFormat(format!("ffprobe unavailable for video: {e}"))
            })?;

        if !output.status.success() {
            return Err(AppError::DecodeFailed {
                path: path.to_path_buf(),
                reason: "ffprobe failed to inspect video stream".into(),
            });
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let track = parse_ffprobe_output(&stdout, path)?;
        if let Ok(mut cache) = self.probe_cache.lock() {
            if cache.len() >= 128 {
                cache.clear();
            }
            cache.insert(key, track.clone());
        }
        Ok(track)
    }

    fn decode_frame_at(&self, path: &Path, timestamp_ms: u64) -> DomainResult<VideoFrameYuv> {
        let track = self.probe(path)?;
        let clamped_ms = if track.duration_ms > 0 {
            timestamp_ms.min(track.duration_ms.saturating_sub(1))
        } else {
            0
        };
        let secs = format!("{:.3}", clamped_ms as f64 / 1000.0);
        let mut cmd = Command::new("ffmpeg");
        configure_hidden_command(&mut cmd);
        let output = cmd
            .args(["-nostdin", "-v", "error", "-ss", &secs, "-i"])
            .arg(path)
            .args([
                "-frames:v",
                "1",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "yuv420p",
                "-",
            ])
            .output()
            .map_err(|e| AppError::DecodeFailed {
                path: path.to_path_buf(),
                reason: format!("ffmpeg failed: {e}"),
            })?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(AppError::DecodeFailed {
                path: path.to_path_buf(),
                reason: format!("ffmpeg exited with {}: {}", output.status, stderr.trim()),
            });
        }
        let y_len = (track.width as usize) * (track.height as usize);
        let uv_len = (track.width as usize).div_ceil(2) * (track.height as usize).div_ceil(2);
        if output.stdout.len() < y_len + uv_len * 2 {
            return Err(AppError::DecodeFailed {
                path: path.to_path_buf(),
                reason: "incomplete YUV420p frame from ffmpeg".into(),
            });
        }
        Ok(VideoFrameYuv {
            width: track.width,
            height: track.height,
            pts_ms: timestamp_ms,
            y_plane: output.stdout[..y_len].to_vec(),
            u_plane: output.stdout[y_len..y_len + uv_len].to_vec(),
            v_plane: output.stdout[y_len + uv_len..y_len + uv_len * 2].to_vec(),
        })
    }
}
