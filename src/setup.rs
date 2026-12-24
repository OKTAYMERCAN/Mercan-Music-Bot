//! First-run setup.
//!
//! * `config.env` next to the program holds the bot token. If it is missing,
//!   the program asks for the token and creates the file.
//! * `tools/` next to the program holds fallback copies of yt-dlp, ffmpeg and
//!   deno. Compatible system tools are preferred; only missing/incompatible
//!   tools are downloaded into this folder after asking.

use std::env::consts::{ARCH, OS};
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use crate::i18n::Language;
use crate::Error;

const CONFIG_FILE: &str = "config.env";
const TOKEN_KEY: &str = "DISCORD_TOKEN";

/// Where the helper programs are, as used by the rest of the bot.
pub struct Tools {
    pub ytdlp: PathBuf,
    pub ffmpeg: PathBuf,
    pub deno: PathBuf,
    /// PATH with the selected Deno directory first, followed by the system PATH.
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
        deno: PathBuf::from("deno"),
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
    let dir = exe
        .parent()
        .ok_or("Cannot find the folder this program is in")?;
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
            p.len() >= min
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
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
pub fn load_token(dir: &Path, language: Language) -> Result<String, Error> {
    if let Some(token) = std::env::var(TOKEN_KEY).ok().and_then(|t| clean_token(&t)) {
        return Ok(token);
    }
    let path = dir.join(CONFIG_FILE);
    if let Some(token) = saved_token(&path) {
        return Ok(token);
    }

    println!(
        "{}\n",
        language.text(
            "No bot token found, so this looks like the first run.",
            "Bot tokenı bulunamadı; bu ilk çalıştırma gibi görünüyor."
        )
    );
    println!("{}", language.text("To get a token:", "Token almak için:"));
    println!(
        "  1. {}",
        language.text(
            "Open https://discord.com/developers/applications and click New Application",
            "https://discord.com/developers/applications adresini aç ve New Application'a tıkla"
        )
    );
    println!(
        "  2. {}",
        language.text(
            "Open the Bot tab and click Reset Token",
            "Bot sekmesini aç ve Reset Token'a tıkla"
        )
    );
    println!("  3. {}", language.text("Enable MESSAGE CONTENT INTENT under Privileged Gateway Intents, then Save", "Privileged Gateway Intents altında MESSAGE CONTENT INTENT seçeneğini aç ve Save'e tıkla"));
    println!("     {}", language.text("The bot needs this to read messages that start with a letter and ! (m! initially).", "Botun m! gibi harf ve ! ile başlayan sohbet mesajlarını okuyabilmesi için bu izin gerekli."));
    println!(
        "  4. {}\n",
        language.text(
            "Copy the token and paste it below",
            "Tokenı kopyala ve aşağıya yapıştır"
        )
    );
    for _ in 0..3 {
        let Some(line) = ask(language.text("Bot token: ", "Bot tokenı: ")) else {
            break;
        };
        if let Some(token) = clean_token(&line) {
            save_token(&path, &token)?;
            println!(
                "\n{} {}. {}\n",
                language.text("Saved to", "Şuraya kaydedildi:"),
                path.display(),
                language.text("Keep that file private.", "Bu dosyayı gizli tut.")
            );
            return Ok(token);
        }
        println!("{}", language.text("That does not look like a bot token. It should be one long line with two dots in it. Try again.", "Bu bir bot tokenına benzemiyor. İki nokta içeren tek uzun satır olmalı. Tekrar dene."));
    }
    Err(format!(
        "{} {} {TOKEN_KEY}=...",
        language.text(
            "No bot token. Put it in",
            "Bot tokenı bulunamadı. Şuraya ekle:"
        ),
        path.display()
    )
    .into())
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
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// What a helper program does and who makes the copy that is downloaded.
fn about_tool(name: &str, language: Language) -> (&'static str, &'static str) {
    match name {
        "yt-dlp" => (
            language.text("finds the song on YouTube or SoundCloud and downloads its audio", "YouTube veya SoundCloud'da şarkıyı bulur ve sesini indirir"),
            "the yt-dlp project (https://github.com/yt-dlp/yt-dlp), official release",
        ),
        "deno" => (
            language.text("runs the JavaScript that YouTube needs, so yt-dlp can get the audio", "YouTube'un ihtiyaç duyduğu JavaScript'i çalıştırır; böylece yt-dlp sesi alabilir"),
            "the Deno project (https://github.com/denoland/deno), official release",
        ),
        "ffmpeg" if cfg!(target_os = "macos") => (
            language.text("converts the audio for Discord and, on Linux, routes Steam music to the virtual microphone", "Discord için sesi dönüştürür; Linux'ta Steam müziğini sanal mikrofona yönlendirir"),
            "eugeneware/ffmpeg-static (https://github.com/eugeneware/ffmpeg-static), a community build, because FFmpeg itself only publishes source code",
        ),
        "ffmpeg" => (
            language.text("converts the audio for Discord and, on Linux, routes Steam music to the virtual microphone", "Discord için sesi dönüştürür; Linux'ta Steam müziğini sanal mikrofona yönlendirir"),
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
                url: github(
                    "yt-dlp/yt-dlp",
                    &format!("releases/latest/download/{asset}"),
                ),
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
                url: github(
                    "denoland/deno",
                    &format!("releases/latest/download/deno-{triple}.zip"),
                ),
                pack: Pack::Zip,
                inner: exe("deno"),
            })
        }
        "ffmpeg" => {
            // LGPL builds for Windows and Linux; the macOS build is the only one on GitHub.
            let btbn = |asset: &str, pack| Download {
                url: github(
                    "BtbN/FFmpeg-Builds",
                    &format!("releases/download/latest/ffmpeg-master-latest-{asset}"),
                ),
                pack,
                inner: exe("ffmpeg"),
            };
            let mac = |asset: &str| Download {
                url: github(
                    "eugeneware/ffmpeg-static",
                    &format!("releases/latest/download/{asset}"),
                ),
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

/// Check whether a candidate binary can be executed.
fn is_executable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
    }

    #[cfg(not(unix))]
    {
        true
    }
}

/// Find a program in the original system PATH.
fn find_in_system_path(name: &str) -> Option<PathBuf> {
    let executable = exe(name);
    let path = std::env::var_os("PATH")?;

    std::env::split_paths(&path)
        .map(|directory| directory.join(&executable))
        .find(|candidate| is_executable(candidate))
}

/// Find a program installed beside the application.
fn find_in_tools_dir(tools_dir: &Path, name: &str) -> Option<PathBuf> {
    let candidate = tools_dir.join(exe(name));
    is_executable(&candidate).then_some(candidate)
}

/// Parse a version such as "deno 2.3.1 (stable, release, ...)".
fn parse_version(text: &str) -> Option<(u32, u32, u32)> {
    for token in text.split_whitespace() {
        let candidate = token.trim_start_matches(|c: char| !c.is_ascii_digit());
        let mut parts = candidate.split('.');

        let Some(major_text) = parts.next() else {
            continue;
        };
        let Some(minor_text) = parts.next() else {
            continue;
        };
        let Some(patch_text) = parts.next() else {
            continue;
        };

        let patch_digits: String = patch_text
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();

        if let (Ok(major), Ok(minor), Ok(patch)) = (
            major_text.parse::<u32>(),
            minor_text.parse::<u32>(),
            patch_digits.parse::<u32>(),
        ) {
            return Some((major, minor, patch));
        }
    }
    None
}

async fn checked_output(path: &Path, args: &[&str]) -> Result<std::process::Output, Error> {
    let run = tokio::process::Command::new(path)
        .args(args)
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(Duration::from_secs(60), run)
        .await
        .map_err(|_| format!("{} did not respond in time", path.display()))??;
    if !output.status.success() {
        return Err(format!("{} exited with {}", path.display(), output.status).into());
    }
    Ok(output)
}

/// Verify that a tool works and supports the features this project needs.
async fn verify(path: &Path, name: &str) -> Result<(), Error> {
    match name {
        "yt-dlp" => {
            let version = checked_output(path, &["--version"]).await?;
            let version_text = String::from_utf8_lossy(&version.stdout);
            if version_text.trim().is_empty() {
                return Err("yt-dlp returned an empty version".into());
            }

            // The YouTube extractor needs yt-dlp's JavaScript runtime support.
            let help = checked_output(path, &["--help"]).await?;
            let help_text = format!(
                "{}\n{}",
                String::from_utf8_lossy(&help.stdout),
                String::from_utf8_lossy(&help.stderr),
            );
            if !help_text.contains("--js-runtimes") {
                return Err("yt-dlp is too old: --js-runtimes support is missing".into());
            }
        }
        "deno" => {
            let output = checked_output(path, &["--version"]).await?;
            let version_text = format!(
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let version =
                parse_version(&version_text).ok_or("Could not determine the Deno version")?;
            if version < (2, 3, 0) {
                return Err(format!(
                    "Deno 2.3.0 or newer is required; found {}.{}.{}",
                    version.0, version.1, version.2
                )
                .into());
            }
        }
        "ffmpeg" => {
            checked_output(path, &["-version"]).await?;
            let encoders = checked_output(path, &["-hide_banner", "-encoders"]).await?;
            let encoder_text = format!(
                "{}\n{}",
                String::from_utf8_lossy(&encoders.stdout),
                String::from_utf8_lossy(&encoders.stderr),
            );
            if !encoder_text.lines().any(|line| line.contains("pcm_f32le")) {
                return Err("FFmpeg does not include the pcm_f32le encoder".into());
            }

            // On Linux the Steam virtual microphone is exposed through PipeWire's
            // PulseAudio-compatible server, so the FFmpeg Pulse output is required.
            #[cfg(target_os = "linux")]
            {
                let devices = checked_output(path, &["-hide_banner", "-devices"]).await?;
                let device_text = format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&devices.stdout),
                    String::from_utf8_lossy(&devices.stderr),
                );
                if !device_text.lines().any(|line| line.contains("pulse")) {
                    return Err(
                        "FFmpeg has no PulseAudio output device (build with --enable-libpulse)"
                            .into(),
                    );
                }
            }
        }
        _ => return Err(format!("Unknown helper program: {name}").into()),
    }

    Ok(())
}

/// Build a PATH that makes the selected Deno discoverable to yt-dlp.
fn runtime_path(deno: &Path) -> Result<OsString, Error> {
    let mut directories: Vec<PathBuf> = Vec::new();
    if let Some(parent) = deno.parent() {
        directories.push(parent.to_path_buf());
    }
    if let Some(system_path) = std::env::var_os("PATH") {
        for directory in std::env::split_paths(&system_path) {
            if !directories.iter().any(|existing| existing == &directory) {
                directories.push(directory);
            }
        }
    }
    Ok(std::env::join_paths(directories)?)
}

/// Prefer a compatible system tool; otherwise use the app-local copy.
async fn select_existing_tool(tools_dir: &Path, name: &str) -> Option<PathBuf> {
    if let Some(system_path) = find_in_system_path(name) {
        match verify(&system_path, name).await {
            Ok(()) => {
                println!("Using system {name}: {}", system_path.display());
                return Some(system_path);
            }
            Err(error) => println!("System {name} is present but incompatible: {error}"),
        }
    }

    if let Some(local_path) = find_in_tools_dir(tools_dir, name) {
        match verify(&local_path, name).await {
            Ok(()) => {
                println!("Using app-local {name}: {}", local_path.display());
                return Some(local_path);
            }
            Err(error) => println!("App-local {name} is present but incompatible: {error}"),
        }
    }

    None
}

/// Makes sure yt-dlp, FFmpeg and Deno are available, downloading only the
/// missing or incompatible programs into the application's tools/ directory.
pub async fn ensure_tools(dir: &Path, language: Language) -> Result<(), Error> {
    let tools_dir = dir.join("tools");
    std::fs::create_dir_all(&tools_dir)?;

    let mut selected: Vec<(&'static str, PathBuf)> = Vec::new();
    let mut missing: Vec<&'static str> = Vec::new();

    for name in ["yt-dlp", "ffmpeg", "deno"] {
        if let Some(path) = select_existing_tool(&tools_dir, name).await {
            selected.push((name, path));
        } else {
            missing.push(name);
        }
    }

    if !missing.is_empty() {
        println!(
            "{}\n",
            language.text(
                "These tools are missing or incompatible:",
                "Bu araçlar eksik veya uyumsuz:"
            )
        );

        for name in &missing {
            let (what, who) = about_tool(name, language);
            println!("  {name}: {what}");
            println!("    {}: {who}", language.text("Made by", "Geliştirici"));
            match download_for(name) {
                Some(download) => println!(
                    "    {}: {}",
                    language.text("Download", "İndirme"),
                    download.url
                ),
                None => {
                    println!("    {}", language.text(
                    "No automatic download is available for this system. Install it yourself.",
                    "Bu sistem için otomatik indirme yok. Kendin kurmalısın."
                ))
                }
            }
            println!();
        }

        println!("{}", language.text(
            "Downloads come from the projects' official release pages or the listed FFmpeg community build. Licenses are in THIRD_PARTY_LICENSES.md.",
            "İndirmeler projelerin resmî sürüm sayfalarından veya listelenen FFmpeg topluluk derlemesinden gelir. Lisanslar THIRD_PARTY_LICENSES.md dosyasındadır."
        ));
        println!(
            "{} {}",
            language.text("Download location:", "İndirme konumu:"),
            tools_dir.display()
        );

        let answer = ask(language.text(
            "Download only the missing or incompatible tools now? [Y/n] ",
            "Yalnızca eksik veya uyumsuz araçlar şimdi indirilsin mi? [E/h] ",
        ))
        .unwrap_or_default();
        if answer.to_lowercase().starts_with('n') || answer.to_lowercase().starts_with('h') {
            return Err(format!(
                "{} {}. {}",
                language.text("Cannot run without:", "Bunlar olmadan çalışamaz:"),
                missing.join(", "),
                language.text(
                    "Place compatible copies in the app's tools/ folder, or restart and approve the download.",
                    "Uyumlu dosyaları uygulamanın tools/ klasörüne koy veya yeniden başlatıp indirmeyi onayla."
                )
            ).into());
        }

        let client = reqwest::Client::builder()
            .user_agent("mercan-music-bot")
            .connect_timeout(Duration::from_secs(20))
            .build()?;

        for name in &missing {
            install(&client, &tools_dir, name, language).await?;
            let path = find_in_tools_dir(&tools_dir, name)
                .ok_or_else(|| format!("{name} was not found after installation"))?;
            verify(&path, name).await?;
            selected.push((*name, path));
        }
        println!();
    }

    let selected_path = |name: &str| {
        selected
            .iter()
            .find(|(tool_name, _)| *tool_name == name)
            .map(|(_, path)| path.clone())
    };

    let ytdlp = selected_path("yt-dlp").ok_or("yt-dlp is missing")?;
    let ffmpeg = selected_path("ffmpeg").ok_or("ffmpeg is missing")?;
    let deno = selected_path("deno").ok_or("Deno is missing")?;
    let path = runtime_path(&deno)?;
    let ytdlp_managed = ytdlp.starts_with(&tools_dir);

    let cookies = Some(dir.join("cookies.txt")).filter(|path| path.is_file());
    if cookies.is_some() {
        println!(
            "{}",
            language.text(
                "Using cookies.txt for YouTube sign-in.",
                "YouTube oturumu için cookies.txt kullanılıyor."
            )
        );
    }

    let _ = TOOLS.set(Tools {
        ytdlp,
        ffmpeg,
        deno,
        path,
        ytdlp_managed,
        cookies,
    });

    if ytdlp_managed {
        println!(
            "{}",
            language.text(
                "Checking for yt-dlp updates...",
                "yt-dlp güncellemeleri kontrol ediliyor..."
            )
        );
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

async fn install(
    client: &reqwest::Client,
    tools_dir: &Path,
    name: &str,
    language: Language,
) -> Result<(), Error> {
    let spec = download_for(name).ok_or_else(|| {
        format!("There is no automatic download of {name} for {OS}/{ARCH}. Install it yourself so it is on PATH.")
    })?;
    let target = tools_dir.join(exe(name));
    let part = tools_dir.join(format!("{name}.download"));

    let result = async {
        fetch(client, &spec.url, &part, name, language)
            .await
            .map_err(|e| match language {
                Language::English => format!("Downloading {name} failed: {e}"),
                Language::Turkish => format!("{name} indirilirken hata oluştu: {e}"),
            })?;
        let (from, to, inner, pack) = (part.clone(), target.clone(), spec.inner.clone(), spec.pack);
        tokio::task::spawn_blocking(move || unpack(&from, &to, pack, &inner))
            .await?
            .map_err(|e| match language {
                Language::English => format!("Unpacking {name} failed: {e}"),
                Language::Turkish => format!("{name} arşivi açılırken hata oluştu: {e}"),
            })?;
        verify(&target, name).await.map_err(|e| match language {
            Language::English => format!("{name} was downloaded but does not run: {e}"),
            Language::Turkish => format!("{name} indirildi ancak çalışmıyor: {e}"),
        })?;
        Ok::<(), Error>(())
    }
    .await;

    let _ = std::fs::remove_file(&part);
    if result.is_err() {
        let _ = std::fs::remove_file(&target);
    }
    result?;
    println!("  {name} {}", language.text("is ready.", "hazır."));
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

async fn fetch(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    label: &str,
    language: Language,
) -> Result<(), Error> {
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
                Some(total) => print!(
                    "\r  {} {label}: {:>3}% ({size} MB)",
                    language.text("Downloading", "İndiriliyor"),
                    done * 100 / total
                ),
                None => print!(
                    "\r  {} {label}: {size} MB",
                    language.text("Downloading", "İndiriliyor")
                ),
            }
            let _ = io::stdout().flush();
        }
    }
    file.flush()?;
    println!(
        "\r  {} {label}: {} ({} MB)        ",
        language.text("Downloading", "İndiriliyor"),
        language.text("done", "tamamlandı"),
        done / 1_000_000
    );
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
        if target.exists() {
            std::fs::remove_file(target)?;
        }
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

#[cfg(test)]
mod tests {
    use super::clean_token;

    #[test]
    fn accepts_pasted_tokens() {
        let token = "MTIzNDU2Nzg5MDEyMzQ1Njc4.GaBcDe.abc-DEF_123xyzabc-DEF_123";
        assert_eq!(clean_token(token).as_deref(), Some(token));
        assert_eq!(
            clean_token(&format!("  \"{token}\"  ")).as_deref(),
            Some(token)
        );
        assert_eq!(clean_token(&format!("Bot {token}")).as_deref(), Some(token));
    }

    #[test]
    fn rejects_other_text() {
        for bad in [
            "",
            "hello",
            "a.b",
            "a..c",
            "a.b.c.d",
            "not.a.token",
            "a b.c.d",
            "DISCORD_TOKEN=a.b.c",
            "a.b.c$",
        ] {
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
        let dir = std::env::temp_dir().join(format!(
            "mercan-music-bot-test-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn check(dir: &std::path::Path, target: &std::path::Path) {
        assert_eq!(std::fs::read(target).unwrap(), PROGRAM);
        assert!(
            !target.with_extension("tmp").exists(),
            "temporary file left behind"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(target).unwrap().permissions().mode() & 0o111,
                0o111
            );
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
        let mut gz = flate2::write::GzEncoder::new(
            File::create(&archive).unwrap(),
            flate2::Compression::fast(),
        );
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
        for (name, data) in [
            ("pkg/bin/ffprobe", &b"other"[..]),
            ("pkg/LICENSE.txt", b"text"),
            ("pkg/bin/tool", PROGRAM),
        ] {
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
        zip.start_file("pkg/other", zip::write::SimpleFileOptions::default())
            .unwrap();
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
        for (name, data) in [
            ("pkg/bin/ffprobe", &b"other"[..]),
            ("pkg/bin/tool", PROGRAM),
        ] {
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
