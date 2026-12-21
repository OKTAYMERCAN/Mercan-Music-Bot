//! First-run setup.
//!
//! * `config.env` next to the program holds the bot token. If it is missing,
//!   the program asks for the token and creates the file.
//! * `tools/` next to the program holds yt-dlp, ffmpeg and deno. Anything that
//!   is neither there nor on PATH is downloaded after asking.

use std::env::consts::{ARCH, OS};
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use crate::Error;

const CONFIG_FILE: &str = "config.env";
const TOKEN_KEY: &str = "DISCORD_TOKEN";

/// Where the helper programs are, as used by the rest of the bot.
pub struct Tools {
    pub ytdlp: PathBuf,
    pub ffmpeg: PathBuf,
    /// PATH for child processes: the tools folder comes first so yt-dlp finds deno.
    pub path: OsString,
    /// True if yt-dlp is our own copy, which is safe to self-update.
    pub ytdlp_managed: bool,
    /// `cookies.txt` next to the program, if the user put one there.
    pub cookies: Option<PathBuf>,
}

static TOOLS: OnceLock<Tools> = OnceLock::new();

pub fn tools() -> &'static Tools {
    TOOLS.get_or_init(|| Tools {
        ytdlp: PathBuf::from("yt-dlp"),
        ffmpeg: PathBuf::from("ffmpeg"),
        path: std::env::var_os("PATH").unwrap_or_default(),
        ytdlp_managed: false,
        cookies: None,
    })
}

/// The folder that holds `config.env` and `tools/`: the one the program is in.
/// Set MUSICBOT_HOME to use another folder.
pub fn app_dir() -> Result<PathBuf, Error> {
    if let Some(dir) = std::env::var_os("MUSICBOT_HOME") {
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir)?;
        return Ok(dir);
    }
    let exe = std::env::current_exe()?;
    let dir = exe.parent().ok_or("Cannot find the folder this program is in")?;
    Ok(dir.to_path_buf())
}

// ---------------------------------------------------------------- token ----

/// Asks a question on the console. `None` means the input is closed.
fn ask(question: &str) -> Option<String> {
    print!("{question}");
    let _ = io::stdout().flush();
    let mut line = String::new();
    match io::stdin().lock().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line.trim().to_string()),
    }
}

/// Accepts what people actually paste: quotes and a leading "Bot " are removed.
/// A Discord bot token is three parts separated by dots, roughly 24 + 6 + 27
/// characters; the minimums below are lower than that so no real token is refused.
pub fn clean_token(raw: &str) -> Option<String> {
    let token = raw.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    let token = token.strip_prefix("Bot ").unwrap_or(token).trim();
    let parts: Vec<&str> = token.split('.').collect();
    let valid = parts.len() == 3
        && parts.iter().zip([18, 5, 20]).all(|(p, min)| {
            p.len() >= min && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        });
    valid.then(|| token.to_string())
}

fn saved_token(path: &Path) -> Option<String> {
    let items = dotenvy::from_path_iter(path).ok()?;
    items
        .flatten()
        .find(|(key, _)| key == TOKEN_KEY)
        .and_then(|(_, value)| clean_token(&value))
}

fn save_token(path: &Path, token: &str) -> Result<(), Error> {
    let text = format!(
        "# Mercan Music Bot settings.\n# Keep this file private: anyone with the token controls your bot.\n{TOKEN_KEY}={token}\n"
    );
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(text.as_bytes())?;
    Ok(())
}

/// Returns the bot token, asking for it (and saving it) on the first run.
pub fn load_token(dir: &Path) -> Result<String, Error> {
    if let Some(token) = std::env::var(TOKEN_KEY).ok().and_then(|t| clean_token(&t)) {
        return Ok(token);
    }
    let path = dir.join(CONFIG_FILE);
    if let Some(token) = saved_token(&path) {
        return Ok(token);
    }

    println!("No bot token found, so this looks like the first run.\n");
    println!("To get a token:");
    println!("  1. Open https://discord.com/developers/applications and click New Application");
    println!("  2. Open the Bot tab and click Reset Token");
    println!("  3. On the same page, switch on MESSAGE CONTENT INTENT (under Privileged Gateway Intents) and click Save");
    println!("     The bot reads chat messages that start with a letter and ! (m! at first) so it needs this");
    println!("  4. Copy the token and paste it below\n");
    for _ in 0..3 {
        let Some(line) = ask("Bot token: ") else { break };
        if let Some(token) = clean_token(&line) {
            save_token(&path, &token)?;
            println!("\nSaved to {}. Keep that file private.\n", path.display());
            return Ok(token);
        }
        println!("That does not look like a bot token. It is one long line of letters and numbers with two dots in it. Try again.");
    }
    Err(format!("No bot token. Put it in {} as {TOKEN_KEY}=...", path.display()).into())
}


/// Optional Steam group voice configuration. No Steam password is stored here.
#[derive(Clone, Debug)]
pub struct SteamConfig {
    pub group_name: String,
    pub voice_channel_name: String,
    pub volume: f32,
    pub chrome_path: Option<PathBuf>,
}

/// Read a setting from the process environment first, then from config.env.
fn setting(dir: &Path, key: &str) -> Option<String> {
    if let Ok(value) = std::env::var(key) {
        let value = value.trim().to_string();
        if !value.is_empty() {
            return Some(value);
        }
    }

    let path = dir.join(CONFIG_FILE);
    dotenvy::from_path_iter(path)
        .ok()?
        .flatten()
        .find(|(name, _)| name == key)
        .and_then(|(_, value)| {
            let value = value.trim().to_string();
            (!value.is_empty()).then_some(value)
        })
}

/// Returns an empty option when Steam is not configured, leaving Discord-only use unchanged.
pub fn load_steam_config(dir: &Path) -> Result<Option<SteamConfig>, Error> {
    let group_name = setting(dir, "STEAM_GROUP_NAME");
    let voice_channel_name = setting(dir, "STEAM_VOICE_CHANNEL_NAME");

    if group_name.is_none() && voice_channel_name.is_none() {
        return Ok(None);
    }

    let (Some(group_name), Some(voice_channel_name)) = (group_name, voice_channel_name) else {
        return Err(
            "Steam music needs both STEAM_GROUP_NAME and STEAM_VOICE_CHANNEL_NAME in config.env."
                .into(),
        );
    };

    let volume = match setting(dir, "STEAM_VOLUME") {
        Some(value) => value
            .parse::<f32>()
            .map_err(|_| format!("STEAM_VOLUME must be a number from 0 to 1, not {value:?}"))?,
        None => 0.4,
    };
    if !volume.is_finite() || !(0.0..=1.0).contains(&volume) {
        return Err("STEAM_VOLUME must be between 0 and 1.".into());
    }

    Ok(Some(SteamConfig {
        group_name,
        voice_channel_name,
        volume,
        chrome_path: setting(dir, "STEAM_CHROME").map(PathBuf::from),
    }))
}

// ---------------------------------------------------------------- tools ----

#[derive(Clone, Copy)]
enum Pack {
    /// The download is the program itself.
    Raw,
    Gz,
    Zip,
    TarXz,
}

struct Download {
    url: String,
    pack: Pack,
    /// File name to pick out of an archive.
    inner: String,
}

fn exe(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.to_string() }
}

/// What a helper program does and who makes the copy that is downloaded.
fn about_tool(name: &str) -> (&'static str, &'static str) {
    match name {
        "yt-dlp" => (
            "finds the song on YouTube or SoundCloud and downloads its audio",
            "the yt-dlp project (https://github.com/yt-dlp/yt-dlp), official release",
        ),
        "deno" => (
            "runs the JavaScript that YouTube needs, so yt-dlp can get the audio",
            "the Deno project (https://github.com/denoland/deno), official release",
        ),
        "ffmpeg" if cfg!(target_os = "macos") => (
            "converts the audio so Discord can play it",
            "eugeneware/ffmpeg-static (https://github.com/eugeneware/ffmpeg-static), a community build, because FFmpeg itself only publishes source code",
        ),
        "ffmpeg" => (
            "converts the audio so Discord can play it",
            "BtbN/FFmpeg-Builds (https://github.com/BtbN/FFmpeg-Builds), a well-known community build, because FFmpeg itself only publishes source code",
        ),
        _ => ("", ""),
    }
}

fn download_for(name: &str) -> Option<Download> {
    let github = |repo: &str, path: &str| format!("https://github.com/{repo}/{path}");
    match name {
        "yt-dlp" => {
            let asset = match (OS, ARCH) {
                ("windows", "x86_64") => "yt-dlp.exe",
                ("windows", "aarch64") => "yt-dlp_arm64.exe",
                ("linux", "x86_64") => "yt-dlp_linux",
                ("linux", "aarch64") => "yt-dlp_linux_aarch64",
                ("macos", _) => "yt-dlp_macos",
                _ => return None,
            };
            Some(Download {
                url: github("yt-dlp/yt-dlp", &format!("releases/latest/download/{asset}")),
                pack: Pack::Raw,
                inner: String::new(),
            })
        }
        "deno" => {
            let triple = match (OS, ARCH) {
                ("windows", "x86_64") => "x86_64-pc-windows-msvc",
                ("windows", "aarch64") => "aarch64-pc-windows-msvc",
                ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
                ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
                ("macos", "x86_64") => "x86_64-apple-darwin",
                ("macos", "aarch64") => "aarch64-apple-darwin",
                _ => return None,
            };
            Some(Download {
                url: github("denoland/deno", &format!("releases/latest/download/deno-{triple}.zip")),
                pack: Pack::Zip,
                inner: exe("deno"),
            })
        }
        "ffmpeg" => {
            // LGPL builds for Windows and Linux; the macOS build is the only one on GitHub.
            let btbn = |asset: &str, pack| Download {
                url: github("BtbN/FFmpeg-Builds", &format!("releases/download/latest/ffmpeg-master-latest-{asset}")),
                pack,
                inner: exe("ffmpeg"),
            };
            let mac = |asset: &str| Download {
                url: github("eugeneware/ffmpeg-static", &format!("releases/latest/download/{asset}")),
                pack: Pack::Gz,
                inner: String::new(),
            };
            Some(match (OS, ARCH) {
                ("windows", "x86_64") => btbn("win64-lgpl.zip", Pack::Zip),
                ("windows", "aarch64") => btbn("winarm64-lgpl.zip", Pack::Zip),
                ("linux", "x86_64") => btbn("linux64-lgpl.tar.xz", Pack::TarXz),
                ("linux", "aarch64") => btbn("linuxarm64-lgpl.tar.xz", Pack::TarXz),
                ("macos", "aarch64") => mac("ffmpeg-darwin-arm64.gz"),
                ("macos", "x86_64") => mac("ffmpeg-darwin-x64.gz"),
                _ => return None,
            })
        }
        _ => None,
    }
}

/// Our own copy first, then whatever is installed on the system.
fn find(tools_dir: &Path, name: &str) -> Option<PathBuf> {
    let local = tools_dir.join(exe(name));
    if local.is_file() {
        return Some(local);
    }
    which::which(name).ok()
}

/// yt-dlp must be recent, so a copy installed by the system (often months old)
/// is not used. Only `tools/yt-dlp` or the file named by MUSICBOT_YTDLP counts.
fn find_ytdlp(tools_dir: &Path) -> Option<PathBuf> {
    if let Some(custom) = std::env::var_os("MUSICBOT_YTDLP") {
        let custom = PathBuf::from(custom);
        if custom.is_file() {
            return Some(custom);
        }
    }
    let local = tools_dir.join(exe("yt-dlp"));
    local.is_file().then_some(local)
}

fn find_tool(tools_dir: &Path, name: &str) -> Option<PathBuf> {
    if name == "yt-dlp" {
        find_ytdlp(tools_dir)
    } else {
        find(tools_dir, name)
    }
}

/// Makes sure yt-dlp, ffmpeg and deno are available, downloading what is missing.
pub async fn ensure_tools(dir: &Path) -> Result<(), Error> {
    let tools_dir = dir.join("tools");
    let missing: Vec<&str> = ["yt-dlp", "ffmpeg", "deno"]
        .into_iter()
        .filter(|name| find_tool(&tools_dir, name).is_none())
        .collect();

    if !missing.is_empty() {
        println!("The bot needs these programs and could not find them:\n");
        for name in &missing {
            let (what, who) = about_tool(name);
            println!("  {name}: {what}");
            println!("    Made by: {who}");
            match download_for(name) {
                Some(download) => println!("    Download: {}", download.url),
                None => println!("    No download is available for this system. Install it yourself."),
            }
            println!();
        }
        println!("These downloads come only from GitHub, and the license of each is in THIRD_PARTY_LICENSES.md.");
        println!("It goes into {} (about 150 MB to download, 300 MB on disk).", tools_dir.display());
        let answer = ask("Download them now? [Y/n] ").unwrap_or_default();
        if answer.to_lowercase().starts_with('n') {
            return Err(format!(
                "Cannot run without: {}. Install them so they are on PATH, or start again and answer Y.",
                missing.join(", ")
            )
            .into());
        }
        std::fs::create_dir_all(&tools_dir)?;
        let client = reqwest::Client::builder()
            .user_agent("mercan-music-bot")
            .connect_timeout(Duration::from_secs(20))
            .build()?;
        for name in &missing {
            install(&client, &tools_dir, name).await?;
        }
        println!();
    }

    let ytdlp = find_ytdlp(&tools_dir).ok_or("yt-dlp is missing")?;
    let ffmpeg = find(&tools_dir, "ffmpeg").ok_or("ffmpeg is missing")?;
    let old_path = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(std::iter::once(tools_dir.clone()).chain(std::env::split_paths(&old_path)))?;
    let ytdlp_managed = ytdlp.starts_with(&tools_dir) && std::env::var_os("MUSICBOT_YTDLP").is_none();

    let cookies = Some(dir.join("cookies.txt")).filter(|p| p.is_file());
    if cookies.is_some() {
        println!("Using cookies.txt for YouTube sign-in.");
    }
    let _ = TOOLS.set(Tools { ytdlp, ffmpeg, path, ytdlp_managed, cookies });
    if ytdlp_managed {
        println!("Checking for yt-dlp updates...");
        update_ytdlp().await;
    }
    Ok(())
}

/// YouTube changes often and yt-dlp must keep up, so our own copy updates itself.
pub async fn update_ytdlp() {
    let tools = tools();
    if !tools.ytdlp_managed {
        return;
    }
    let run = tokio::process::Command::new(&tools.ytdlp)
        .arg("-U")
        .env("PATH", &tools.path)
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(Duration::from_secs(120), run).await {
        Ok(Ok(out)) => {
            let last_line = |bytes: &[u8]| {
                String::from_utf8_lossy(bytes)
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("no details")
                    .to_string()
            };
            if out.status.success() {
                tracing::info!("yt-dlp: {}", last_line(&out.stdout));
            } else {
                tracing::warn!("Could not update yt-dlp: {}", last_line(&out.stderr));
            }
        }
        _ => tracing::warn!("Could not check for yt-dlp updates"),
    }
}

async fn install(client: &reqwest::Client, tools_dir: &Path, name: &str) -> Result<(), Error> {
    let spec = download_for(name).ok_or_else(|| {
        format!("There is no automatic download of {name} for {OS}/{ARCH}. Install it yourself so it is on PATH.")
    })?;
    let target = tools_dir.join(exe(name));
    let part = tools_dir.join(format!("{name}.download"));

    let result = async {
        fetch(client, &spec.url, &part, name)
            .await
            .map_err(|e| format!("Downloading {name} failed: {e}"))?;
        let (from, to, inner, pack) = (part.clone(), target.clone(), spec.inner.clone(), spec.pack);
        tokio::task::spawn_blocking(move || unpack(&from, &to, pack, &inner))
            .await?
            .map_err(|e| format!("Unpacking {name} failed: {e}"))?;
        verify(&target, name)
            .await
            .map_err(|e| format!("{name} was downloaded but does not run: {e}"))?;
        Ok::<(), Error>(())
    }
    .await;

    let _ = std::fs::remove_file(&part);
    if result.is_err() {
        let _ = std::fs::remove_file(&target);
    }
    result?;
    println!("  {name} is ready.");
    Ok(())
}

/// "error sending request: connection refused: ..." instead of only the first part.
fn describe(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(inner) = source {
        let part = inner.to_string();
        if !text.contains(&part) {
            text = format!("{text}: {part}");
        }
        source = inner.source();
    }
    text
}

async fn fetch(client: &reqwest::Client, url: &str, dest: &Path, label: &str) -> Result<(), Error> {
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|e| describe(&e))?
        .error_for_status()
        .map_err(|e| describe(&e))?;
    let total = response.content_length().filter(|t| *t > 0);
    let mut file = File::create(dest)?;
    let (mut done, mut shown) = (0u64, u64::MAX);

    loop {
        let chunk = tokio::time::timeout(Duration::from_secs(60), response.chunk())
            .await
            .map_err(|_| "the download stalled")?
            .map_err(|e| describe(&e))?;
        let Some(chunk) = chunk else { break };
        file.write_all(&chunk)?;
        done += chunk.len() as u64;

        let step = match total {
            Some(total) => done * 100 / total / 5,
            None => done / 5_000_000,
        };
        if step != shown {
            shown = step;
            let size = done / 1_000_000;
            match total {
                Some(total) => print!("\r  Downloading {label}: {:>3}% ({size} MB)", done * 100 / total),
                None => print!("\r  Downloading {label}: {size} MB"),
            }
            let _ = io::stdout().flush();
        }
    }
    file.flush()?;
    println!("\r  Downloading {label}: done ({} MB)        ", done / 1_000_000);
    Ok(())
}

fn unpack(archive: &Path, target: &Path, pack: Pack, inner: &str) -> Result<(), Error> {
    let temp = target.with_extension("tmp");
    let result = (|| -> Result<(), Error> {
        match pack {
            Pack::Raw => std::fs::copy(archive, &temp).map(|_| ())?,
            Pack::Gz => {
                let mut input = flate2::read::GzDecoder::new(File::open(archive)?);
                io::copy(&mut input, &mut File::create(&temp)?)?;
            }
            Pack::Zip => {
                let mut zip = zip::ZipArchive::new(File::open(archive)?)?;
                let mut found = false;
                for i in 0..zip.len() {
                    let mut entry = zip.by_index(i)?;
                    // An entry with an unreadable name is skipped, not fatal.
                    let file_name = entry
                        .name()
                        .map(|n| n.rsplit(['/', '\\']).next().unwrap_or("").to_string())
                        .unwrap_or_default();
                    if !entry.is_dir() && file_name == inner {
                        io::copy(&mut entry, &mut File::create(&temp)?)?;
                        found = true;
                        break;
                    }
                }
                if !found {
                    return Err(format!("{inner} is not in the archive").into());
                }
            }
            Pack::TarXz => untar_xz(archive, &temp, inner)?,
        }
        make_executable(&temp)?;
        std::fs::rename(&temp, target)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

#[cfg(target_os = "linux")]
fn untar_xz(archive: &Path, temp: &Path, inner: &str) -> Result<(), Error> {
    let mut tar = tar::Archive::new(liblzma::read::XzDecoder::new(File::open(archive)?));
    for entry in tar.entries()? {
        let mut entry = entry?;
        let wanted = entry.header().entry_type().is_file()
            && entry.path()?.file_name().is_some_and(|n| n == inner);
        if wanted {
            io::copy(&mut entry, &mut File::create(temp)?)?;
            return Ok(());
        }
    }
    Err(format!("{inner} is not in the archive").into())
}

#[cfg(not(target_os = "linux"))]
fn untar_xz(_: &Path, _: &Path, _: &str) -> Result<(), Error> {
    Err("tar.xz archives are only used on Linux".into())
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), Error> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}

#[cfg(not(unix))]
fn make_executable(_: &Path) -> Result<(), Error> {
    Ok(())
}

/// Runs `<tool> --version` to make sure the download is a working program.
async fn verify(path: &Path, name: &str) -> Result<(), Error> {
    let flag = if name == "ffmpeg" { "-version" } else { "--version" };
    let run = tokio::process::Command::new(path).arg(flag).kill_on_drop(true).output();
    let out = tokio::time::timeout(Duration::from_secs(60), run)
        .await
        .map_err(|_| "it did not start in time")??;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("it exited with {}", out.status).into())
    }
}

#[cfg(test)]
mod tests {
    use super::clean_token;

    #[test]
    fn accepts_pasted_tokens() {
        let token = "MTIzNDU2Nzg5MDEyMzQ1Njc4.GaBcDe.abc-DEF_123xyzabc-DEF_123";
        assert_eq!(clean_token(token).as_deref(), Some(token));
        assert_eq!(clean_token(&format!("  \"{token}\"  ")).as_deref(), Some(token));
        assert_eq!(clean_token(&format!("Bot {token}")).as_deref(), Some(token));
    }

    #[test]
    fn rejects_other_text() {
        for bad in ["", "hello", "a.b", "a..c", "a.b.c.d", "not.a.token", "a b.c.d", "DISCORD_TOKEN=a.b.c", "a.b.c$"] {
            assert_eq!(clean_token(bad), None, "{bad}");
        }
    }
}

#[cfg(test)]
mod unpack_tests {
    use super::{unpack, Pack};
    use std::fs::File;
    use std::io::Write;
    use std::path::PathBuf;

    const PROGRAM: &[u8] = b"#!/bin/sh\necho hello\n";

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mercan-music-bot-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn check(dir: &std::path::Path, target: &std::path::Path) {
        assert_eq!(std::fs::read(target).unwrap(), PROGRAM);
        assert!(!target.with_extension("tmp").exists(), "temporary file left behind");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(target).unwrap().permissions().mode() & 0o111, 0o111);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn raw_download() {
        let dir = temp_dir("raw");
        let (archive, target) = (dir.join("a.download"), dir.join("tool"));
        std::fs::write(&archive, PROGRAM).unwrap();
        unpack(&archive, &target, Pack::Raw, "").unwrap();
        check(&dir, &target);
    }

    #[test]
    fn gz_download() {
        let dir = temp_dir("gz");
        let (archive, target) = (dir.join("a.download"), dir.join("tool"));
        let mut gz = flate2::write::GzEncoder::new(File::create(&archive).unwrap(), flate2::Compression::fast());
        gz.write_all(PROGRAM).unwrap();
        gz.finish().unwrap();
        unpack(&archive, &target, Pack::Gz, "").unwrap();
        check(&dir, &target);
    }

    #[test]
    fn zip_picks_the_named_file_from_a_folder() {
        let dir = temp_dir("zip");
        let (archive, target) = (dir.join("a.download"), dir.join("tool"));
        let mut zip = zip::ZipWriter::new(File::create(&archive).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for (name, data) in [("pkg/bin/ffprobe", &b"other"[..]), ("pkg/LICENSE.txt", b"text"), ("pkg/bin/tool", PROGRAM)] {
            zip.start_file(name, options).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
        unpack(&archive, &target, Pack::Zip, "tool").unwrap();
        check(&dir, &target);
    }

    #[test]
    fn zip_without_the_file_fails_cleanly() {
        let dir = temp_dir("zip-missing");
        let (archive, target) = (dir.join("a.download"), dir.join("tool"));
        let mut zip = zip::ZipWriter::new(File::create(&archive).unwrap());
        zip.start_file("pkg/other", zip::write::SimpleFileOptions::default()).unwrap();
        zip.finish().unwrap();
        assert!(unpack(&archive, &target, Pack::Zip, "tool").is_err());
        assert!(!target.exists() && !target.with_extension("tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn tar_xz_picks_the_named_file() {
        let dir = temp_dir("tarxz");
        let (archive, target) = (dir.join("a.download"), dir.join("tool"));
        let xz = liblzma::write::XzEncoder::new(File::create(&archive).unwrap(), 1);
        let mut tar = tar::Builder::new(xz);
        for (name, data) in [("pkg/bin/ffprobe", &b"other"[..]), ("pkg/bin/tool", PROGRAM)] {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append_data(&mut header, name, data).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap();
        unpack(&archive, &target, Pack::TarXz, "tool").unwrap();
        check(&dir, &target);
    }
}


#[cfg(test)]
mod steam_config_tests {
    use super::{load_steam_config, SteamConfig};
    use std::path::PathBuf;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mercan-music-bot-steam-config-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn steam_is_disabled_without_settings() {
        let dir = temp_dir("disabled");
        std::fs::write(dir.join("config.env"), "DISCORD_TOKEN=unused.test.value\n").unwrap();
        assert!(load_steam_config(&dir).unwrap().is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reads_group_voice_and_volume_settings() {
        let dir = temp_dir("configured");
        std::fs::write(
            dir.join("config.env"),
            "STEAM_GROUP_NAME=\"Mercan Friends\"\nSTEAM_VOICE_CHANNEL_NAME=\"Music Room\"\nSTEAM_VOLUME=0.35\n",
        )
        .unwrap();

        let config: SteamConfig = load_steam_config(&dir).unwrap().unwrap();
        assert_eq!(config.group_name, "Mercan Friends");
        assert_eq!(config.voice_channel_name, "Music Room");
        assert!((config.volume - 0.35).abs() < f32::EPSILON);
        assert!(config.chrome_path.is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_incomplete_steam_settings() {
        let dir = temp_dir("incomplete");
        std::fs::write(dir.join("config.env"), "STEAM_GROUP_NAME=\"Mercan Friends\"\n").unwrap();
        assert!(load_steam_config(&dir).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_volume_outside_zero_to_one() {
        let dir = temp_dir("bad-volume");
        std::fs::write(
            dir.join("config.env"),
            "STEAM_GROUP_NAME=Mercan Friends\nSTEAM_VOICE_CHANNEL_NAME=Music\nSTEAM_VOLUME=2\n",
        )
        .unwrap();
        assert!(load_steam_config(&dir).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
