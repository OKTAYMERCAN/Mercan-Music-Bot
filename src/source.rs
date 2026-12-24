//! Finds songs with yt-dlp and streams audio with ffmpeg.

use std::process::{Command, Stdio};

use serde_json::Value;
use songbird::input::{ChildContainer, Input};

use crate::Error;

#[derive(Clone)]
pub struct Song {
    /// Tells apart two entries of the same song.
    pub id: u64,
    pub title: String,
    pub url: String,
    pub requester: String,
    pub audio: AudioInfo,
}

/// Audio format selected by yt-dlp for the source stream. Values are best-effort
/// metadata from the extractor; not every provider exposes all fields.
#[derive(Clone, Default)]
pub struct AudioInfo {
    pub codec: Option<String>,
    pub format_id: Option<String>,
    pub container: Option<String>,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate_hz: Option<u32>,
    pub channels: Option<u8>,
    pub bit_depth: Option<u8>,
}

/// Options every yt-dlp run shares.
fn common_args(command: &mut Command) {
    let tools = crate::setup::tools();
    command.env("PATH", &tools.path);
    if let Some(cookies) = &tools.cookies {
        command.arg("--cookies").arg(cookies);
    }
    command
        // Ignore user/system yt-dlp config so a local config cannot silently
        // change search, playlist, output, or extractor behavior.
        .args(["--ignore-config", "--no-cache-dir", "--no-warnings"])
        .args(["--encoding", "utf-8"])
        .arg("--js-runtimes")
        .arg(format!("deno:{}", tools.deno.display()));
}

async fn ytdlp(extra: &[&str], query: &str) -> Result<Value, Error> {
    let mut command = Command::new(&crate::setup::tools().ytdlp);
    common_args(&mut command);

    if query.starts_with("ytsearch") {
        // Search is a playlist by design. Keep only lightweight candidate
        // metadata here; resolve the chosen video separately afterwards.
        command.args(["--yes-playlist", "--flat-playlist", "--playlist-end", "10"]);
    } else {
        // A pasted video URL should resolve to one video, not its whole playlist.
        command.arg("--no-playlist");
    }

    let mut command = tokio::process::Command::from(command);
    let run = command
        .arg("--dump-single-json")
        .args(extra)
        .arg("--")
        .arg(query)
        .kill_on_drop(true)
        .output();

    let output = tokio::time::timeout(std::time::Duration::from_secs(60), run)
        .await
        .map_err(|_| format!("yt-dlp timed out while resolving {query:?}"))?
        .map_err(|e| format!("could not run yt-dlp: {e}"))?;

    if !output.status.success() {
        return Err(explain(String::from_utf8_lossy(&output.stderr).trim()).into());
    }

    serde_json::from_slice(&output.stdout).map_err(|e| {
        format!(
            "yt-dlp returned invalid JSON for {query:?}: {e}; output began with {:?}",
            String::from_utf8_lossy(&output.stdout)
                .chars()
                .take(300)
                .collect::<String>()
        )
        .into()
    })
}

/// Turns the usual yt-dlp failures into advice the user can act on.
/// Anything unknown is passed through unchanged.
fn explain(stderr: &str) -> String {
    let lower = stderr.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    let hint = if has(&[
        "confirm your age",
        "age-restricted",
        "age restricted",
        "inappropriate for some users",
    ]) {
        "This video is age-restricted. Put a cookies.txt from a signed-in YouTube account next to the bot (see the README)."
    } else if has(&["not a bot", "confirm you’re not", "confirm you're not"]) {
        "YouTube wants a sign-in check for this connection. Put a cookies.txt next to the bot (see the README), or try again later."
    } else if has(&["private video"]) {
        "This video is private."
    } else if has(&["members-only", "members only", "join this channel"]) {
        "This video is for channel members only."
    } else if has(&[
        "not available in your country",
        "blocked it in your country",
        "geo-restrict",
        "geo restrict",
        "who has blocked it",
    ]) {
        "This video is blocked in the country the bot runs in."
    } else if has(&["premieres in", "live event will begin", "this live event"]) {
        "This live stream or premiere has not started yet."
    } else if has(&[
        "video unavailable",
        "has been removed",
        "no longer available",
        "account associated with this video has been terminated",
    ]) {
        "This video was removed or is unavailable."
    } else if has(&["http error 429", "too many requests"]) {
        "YouTube is limiting requests from this connection. Wait a few minutes and try again."
    } else if has(&[
        "requested format is not available",
        "only images are available",
    ]) {
        "YouTube gave no playable audio. Restart the bot so yt-dlp updates; if it keeps happening, add cookies.txt (see the README)."
    } else {
        return stderr.to_string();
    };
    let detail = stderr
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    format!("{hint}\n(yt-dlp: {detail})")
}

/// Extract and normalize a supported YouTube or SoundCloud URL from chat text.
/// This accepts pasted URLs with surrounding punctuation, angle brackets,
/// Markdown link wrappers, and common host-only forms without a scheme.
fn extract_media_url(input: &str) -> Option<String> {
    let needles = [
        "https://",
        "http://",
        "www.youtube.com",
        "youtube.com",
        "youtu.be",
        "www.soundcloud.com",
        "soundcloud.com",
        "on.soundcloud.com",
        "m.soundcloud.com",
    ];

    for token in input.split_whitespace() {
        let lower = token.to_ascii_lowercase();
        let start = needles.iter().filter_map(|needle| lower.find(needle)).min();
        let Some(start) = start else { continue };

        let candidate = token[start..]
            .trim_start_matches(|c: char| matches!(c, '<' | '(' | '[' | '{' | '\'' | '"' | '`'))
            .trim_end_matches(|c: char| {
                matches!(
                    c,
                    '>' | ')' | ']' | '}' | '\'' | '"' | '`' | '.' | ',' | ';' | ':' | '!' | '?'
                )
            });
        if candidate.is_empty() {
            continue;
        }

        let lower_candidate = candidate.to_ascii_lowercase();
        let normalized = if lower_candidate.starts_with("https://") {
            format!("https://{}", &candidate[8..])
        } else if lower_candidate.starts_with("http://") {
            format!("http://{}", &candidate[7..])
        } else {
            format!("https://{candidate}")
        };

        let lower_normalized = normalized.to_ascii_lowercase();
        let without_scheme = lower_normalized
            .strip_prefix("https://")
            .or_else(|| lower_normalized.strip_prefix("http://"))?;
        let authority = without_scheme
            .split(|c| matches!(c, '/' | '?' | '#'))
            .next()?;
        let host = authority
            .rsplit('@')
            .next()?
            .split(':')
            .next()?
            .trim_end_matches('.');
        let host = host.to_ascii_lowercase();
        let supported = host == "youtu.be"
            || host == "youtube.com"
            || host.ends_with(".youtube.com")
            || host == "soundcloud.com"
            || host.ends_with(".soundcloud.com");

        if supported {
            return Some(normalized);
        }
    }

    None
}

/// Split a title/query into Unicode-aware lowercase alphanumeric words.
fn search_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();

    for ch in text.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                current.push(lower);
            }
        } else if !current.is_empty() {
            words.push(std::mem::take(&mut current));
        }
    }

    if !current.is_empty() {
        words.push(current);
    }
    words
}

/// Returns true for exact matches, useful prefixes, or a one-character typo.
fn word_matches(requested: &str, candidate: &str) -> bool {
    if requested == candidate {
        return true;
    }
    if requested.chars().count() >= 4
        && (candidate.contains(requested) || requested.contains(candidate))
    {
        return true;
    }

    let a: Vec<char> = requested.chars().collect();
    let b: Vec<char> = candidate.chars().collect();
    if a.len() < 5 || b.len() < 5 || a.len().abs_diff(b.len()) > 1 {
        return false;
    }

    // Levenshtein distance capped by the small music-search word lengths.
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        current[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            current[j + 1] = (previous[j + 1] + 1)
                .min(current[j] + 1)
                .min(previous[j] + cost);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()] <= 1
}

/// Score one search result against the user's requested words.
fn search_result_score(entry: &Value, requested_words: &[String]) -> (usize, usize, usize) {
    let title_words = search_words(entry["title"].as_str().unwrap_or(""));
    let metadata_words = search_words(&format!(
        "{} {}",
        entry["uploader"].as_str().unwrap_or(""),
        entry["channel"].as_str().unwrap_or("")
    ));

    let title_matches = requested_words
        .iter()
        .filter(|word| {
            title_words
                .iter()
                .any(|candidate| word_matches(word, candidate))
        })
        .count();
    let metadata_matches = requested_words
        .iter()
        .filter(|word| {
            !title_words
                .iter()
                .any(|candidate| word_matches(word, candidate))
                && metadata_words
                    .iter()
                    .any(|candidate| word_matches(word, candidate))
        })
        .count();

    (
        title_matches * 4 + metadata_matches,
        title_matches + metadata_matches,
        title_matches,
    )
}

/// Search result entries are lightweight records. Choose the closest result,
/// and refuse to play an unrelated result when no title words match.
fn select_search_result(info: Value, requested_query: &str) -> Result<Value, Error> {
    let entries = info
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            format!(
                "yt-dlp did not return a search-result list for {requested_query:?}. Check the yt-dlp version and search logs."
            )
        })?;

    let requested_words = search_words(requested_query);
    if entries.is_empty() {
        return Err(format!("No YouTube results were found for {requested_query:?}.").into());
    }

    let candidates = entries
        .iter()
        .filter_map(|entry| entry["title"].as_str())
        .take(10)
        .collect::<Vec<_>>()
        .join(" | ");
    tracing::info!(
        "yt-dlp search candidates for {:?}: {}",
        requested_query,
        candidates
    );

    let mut best: Option<(usize, (usize, usize, usize), &Value)> = None;
    for (index, entry) in entries.iter().enumerate() {
        if entry.is_null() {
            continue;
        }
        let score = search_result_score(entry, &requested_words);
        let should_replace = best
            .as_ref()
            .map(|(best_index, best_score, _)| {
                score > *best_score || (score == *best_score && index < *best_index)
            })
            .unwrap_or(true);
        if should_replace {
            best = Some((index, score, entry));
        }
    }

    let Some((_, score, entry)) = best else {
        return Err(
            format!("No usable YouTube results were found for {requested_query:?}.").into(),
        );
    };

    let minimum_matches = ((requested_words.len() + 1) / 2).max(1);
    if !requested_words.is_empty() && score.1 < minimum_matches {
        return Err(format!(
            "YouTube results did not match {requested_query:?}. Candidates: {candidates}"
        )
        .into());
    }

    let title = entry["title"].as_str().unwrap_or("(title unavailable)");
    tracing::info!(
        "Selected search result for {:?}: {}",
        requested_query,
        title
    );
    Ok(entry.clone())
}

/// Resolve the stable page URL from a flat yt-dlp search entry.
fn search_entry_url(entry: &Value) -> Result<String, Error> {
    for key in ["webpage_url", "original_url", "url"] {
        if let Some(value) = entry.get(key).and_then(Value::as_str) {
            if value.starts_with("https://") || value.starts_with("http://") {
                return Ok(value.to_string());
            }
        }
    }

    let ie_key = entry["ie_key"].as_str().unwrap_or("").to_ascii_lowercase();
    let extractor = entry["extractor"]
        .as_str()
        .unwrap_or("")
        .to_ascii_lowercase();
    let id = entry["id"]
        .as_str()
        .ok_or("Search result has no URL or video ID")?;
    if ie_key.contains("youtube") || extractor.contains("youtube") || id.len() == 11 {
        return Ok(format!("https://www.youtube.com/watch?v={id}"));
    }

    Err("Could not determine the page URL for the selected search result".into())
}

pub async fn find_song(query: &str, id: u64, requester: String) -> Result<Song, Error> {
    let requested_query = query.trim();
    if requested_query.is_empty() {
        return Err("Enter a song name or YouTube/SoundCloud URL.".into());
    }

    tracing::info!("Resolving music request: {requested_query}");
    let media_url = extract_media_url(requested_query);

    // For text searches, first fetch a flat list of candidate titles. Then
    // resolve only the selected video URL to full audio metadata. This avoids
    // interpreting a single stale/partial metadata record as the search result.
    let info = if let Some(url) = media_url {
        ytdlp(&["-f", "bestaudio/best"], &url).await?
    } else {
        let search_query = format!("ytsearch10:{requested_query}");
        let search_info = ytdlp(&[], &search_query).await?;
        let selected = select_search_result(search_info, requested_query)?;
        let selected_url = search_entry_url(&selected)?;
        ytdlp(&["-f", "bestaudio/best"], &selected_url).await?
    };

    if info.get("entries").is_some() {
        return Err(
            "yt-dlp returned a playlist where a single song was expected. Try a direct video link."
                .into(),
        );
    }

    let url = info["webpage_url"]
        .as_str()
        .or_else(|| info["original_url"].as_str())
        .map(str::to_string)
        .or_else(|| {
            let extractor = info["extractor_key"]
                .as_str()
                .or_else(|| info["extractor"].as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if extractor.contains("youtube") {
                info["id"]
                    .as_str()
                    .map(|video_id| format!("https://www.youtube.com/watch?v={video_id}"))
            } else {
                None
            }
        })
        .ok_or("The selected video did not contain a stable page URL")?;

    let title = info["title"].as_str().unwrap_or(&url).to_string();
    tracing::info!("Music request resolved to: {title} ({url})");

    let audio = AudioInfo {
        codec: info["acodec"]
            .as_str()
            .filter(|value| !value.is_empty() && *value != "none")
            .map(str::to_string),
        format_id: info["format_id"].as_str().map(str::to_string),
        container: info["ext"].as_str().map(str::to_string),
        bitrate_kbps: info["abr"]
            .as_f64()
            .or_else(|| info["tbr"].as_f64())
            .filter(|value| *value > 0.0)
            .map(|value| value.round() as u32),
        sample_rate_hz: info["asr"]
            .as_u64()
            .and_then(|value| u32::try_from(value).ok()),
        channels: info["audio_channels"]
            .as_u64()
            .or_else(|| info["channels"].as_u64())
            .and_then(|value| u8::try_from(value).ok()),
        bit_depth: info["bits_per_sample"]
            .as_u64()
            .or_else(|| info["audio_bit_depth"].as_u64())
            .and_then(|value| u8::try_from(value).ok()),
    };

    Ok(Song {
        id,
        title,
        url,
        requester,
        audio,
    })
}

/// Starts a song and routes FFmpeg's PulseAudio output directly to a named sink.
/// This is used by the Steam mode; the Discord mode continues to use Songbird.
pub async fn pulse_process(song: &Song, sink: &str) -> Result<tokio::process::Child, Error> {
    let tools = crate::setup::tools();

    let mut download = Command::new(&tools.ytdlp);
    common_args(&mut download);
    let format_selector = song
        .audio
        .format_id
        .as_deref()
        .map(|id| format!("{id}/bestaudio/best"))
        .unwrap_or_else(|| "bestaudio/best".to_string());
    download
        .args([
            "-q",
            "--no-progress",
            "-f",
            format_selector.as_str(),
            "-o",
            "-",
            "--",
            &song.url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut download = download
        .spawn()
        .map_err(|e| format!("could not run yt-dlp: {e}"))?;

    if let Some(stderr) = download.stderr.take() {
        let title = song.title.clone();
        std::thread::spawn(move || {
            let text = std::io::read_to_string(stderr).unwrap_or_default();
            if !text.trim().is_empty() {
                tracing::warn!("yt-dlp for \"{title}\": {}", explain(text.trim()));
            }
        });
    }
    let audio = download.stdout.take().ok_or("could not read from yt-dlp")?;

    let mut convert = tokio::process::Command::new(&tools.ffmpeg);
    convert
        .args([
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            // The PulseAudio sink already paces playback in real time. -re is
            // unnecessary for this pipe and can add startup latency.
            "-probesize",
            "256k",
            "-analyzeduration",
            "1000000",
            "-i",
            "pipe:0",
        ])
        // Decode any supported source and convert it to a predictable
        // 32-bit float / 48 kHz / stereo PulseAudio stream. Do not normalize
        // or compress: preserve source dynamics and leave headroom for mixing.
        .args([
            "-map",
            "0:a:0",
            "-vn",
            "-af",
            "aresample=48000:resampler=swr:filter_size=64:phase_shift=10",
            "-ar",
            "48000",
            "-ac",
            "2",
            "-c:a",
            "pcm_f32le",
            "-sample_fmt",
            "flt",
            "-f",
            "pulse",
            "-device",
            sink,
            "Mercan Music Bot",
        ])
        // This is an explicit destination, not the user's default output or microphone.
        .env("PULSE_SINK", sink)
        .stdin(Stdio::from(audio))
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .kill_on_drop(true);

    let child = match convert.spawn() {
        Ok(child) => child,
        Err(e) => {
            let _ = download.kill();
            let _ = download.wait();
            return Err(format!("could not start FFmpeg PulseAudio output: {e}").into());
        }
    };

    // Reap yt-dlp after FFmpeg closes its input pipe.
    std::thread::spawn(move || {
        let _ = download.wait();
    });
    Ok(child)
}

/// yt-dlp downloads the audio itself and hands it to ffmpeg through a pipe.
/// Giving ffmpeg the stream address directly fails with "403 Forbidden" on many
/// videos, because YouTube only accepts the way yt-dlp requests the data.
pub async fn audio_input(song: &Song) -> Result<Input, Error> {
    let tools = crate::setup::tools();

    let mut download = Command::new(&tools.ytdlp);
    common_args(&mut download);
    download
        .args([
            "-q",
            "--no-progress",
            "-f",
            "bestaudio/best",
            "-o",
            "-",
            "--",
            &song.url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut download = download
        .spawn()
        .map_err(|e| format!("could not run yt-dlp: {e}"))?;

    // yt-dlp reports problems (age limit, sign-in check...) here; show them in the log.
    if let Some(stderr) = download.stderr.take() {
        let title = song.title.clone();
        std::thread::spawn(move || {
            let text = std::io::read_to_string(stderr).unwrap_or_default();
            if !text.trim().is_empty() {
                tracing::warn!("yt-dlp for \"{title}\": {}", explain(text.trim()));
            }
        });
    }
    let audio = download.stdout.take().ok_or("could not read from yt-dlp")?;

    let mut convert = Command::new(&tools.ffmpeg);
    convert
        .args(["-nostdin", "-loglevel", "error", "-i", "pipe:0"])
        .args([
            "-vn",
            "-f",
            "wav",
            "-c:a",
            "pcm_f32le",
            "-ar",
            "48000",
            "-ac",
            "2",
            "pipe:1",
        ])
        .stdin(Stdio::from(audio))
        .stdout(Stdio::piped());
    let convert = match convert.spawn() {
        Ok(child) => child,
        Err(e) => {
            let _ = download.kill();
            let _ = download.wait();
            return Err(format!("could not run ffmpeg: {e}").into());
        }
    };

    // The last process is the audio source; songbird stops both when the song ends.
    Ok(ChildContainer::from(vec![download, convert]).into())
}

#[cfg(test)]
mod tests {
    use super::explain;

    #[test]
    fn known_errors_get_advice() {
        let age = explain("ERROR: [youtube] abc: Sign in to confirm your age. This video may be inappropriate for some users.");
        assert!(age.contains("age-restricted") && age.contains("yt-dlp:"));
        assert!(
            explain("ERROR: [youtube] x: Sign in to confirm you\u{2019}re not a bot")
                .contains("sign-in check")
        );
        assert!(explain(
            "ERROR: [youtube] x: Private video. Sign in if you've been granted access"
        )
        .contains("private"));
        assert!(explain("ERROR: HTTP Error 429: Too Many Requests").contains("limiting"));
        assert!(
            explain("ERROR: [youtube] x: Requested format is not available")
                .contains("no playable audio")
        );
    }

    #[test]
    fn unknown_errors_pass_through() {
        assert_eq!(explain("ERROR: something new"), "ERROR: something new");
    }

    #[test]
    fn search_selects_the_title_matching_the_request() {
        let info = serde_json::json!({
            "entries": [
                {
                    "title": "Unrelated Artist - Unrelated Track",
                    "webpage_url": "https://www.youtube.com/watch?v=unrelated"
                },
                {
                    "title": "Imagine Dragons - Believer (Official Music Video)",
                    "webpage_url": "https://www.youtube.com/watch?v=believer"
                }
            ]
        });

        let selected = super::select_search_result(info, "Imagine Dragons Believer")
            .expect("matching search result should be selected");

        assert_eq!(
            selected["title"].as_str(),
            Some("Imagine Dragons - Believer (Official Music Video)")
        );
    }

    #[test]
    fn search_accepts_a_single_character_title_typo() {
        let info = serde_json::json!({
            "entries": [
                {
                    "title": "Imagine Dragons - Believer (Official Music Video)",
                    "url": "https://www.youtube.com/watch?v=believer"
                },
                {
                    "title": "Reynmen - İnsafsız (Official Music Video)",
                    "url": "https://www.youtube.com/watch?v=unrelated"
                }
            ]
        });

        let selected = super::select_search_result(info, "Imagine Dragons Beliver")
            .expect("one missing letter in the title should still match");
        assert_eq!(
            selected["title"].as_str(),
            Some("Imagine Dragons - Believer (Official Music Video)")
        );
    }

    #[test]
    fn rejects_unrelated_search_results() {
        let info = serde_json::json!({
            "entries": [
                {
                    "title": "Unrelated Artist - Unrelated Track",
                    "webpage_url": "https://www.youtube.com/watch?v=unrelated"
                }
            ]
        });

        assert!(super::select_search_result(info, "Imagine Dragons Believer").is_err());
    }

    #[test]
    fn extracts_supported_urls_from_chat_text() {
        assert_eq!(
            super::extract_media_url("https://youtu.be/abc123?si=test"),
            Some("https://youtu.be/abc123?si=test".to_string())
        );
        assert_eq!(
            super::extract_media_url("<https://www.youtube.com/watch?v=abc123>"),
            Some("https://www.youtube.com/watch?v=abc123".to_string())
        );
        assert_eq!(
            super::extract_media_url("m!play www.soundcloud.com/artist/track"),
            Some("https://www.soundcloud.com/artist/track".to_string())
        );
        assert_eq!(
            super::extract_media_url("m!play [track](https://soundcloud.com/artist/track)."),
            Some("https://soundcloud.com/artist/track".to_string())
        );
        assert_eq!(super::extract_media_url("https://example.com/video"), None);
    }
}
