//! Optional Steam group voice bridge.
//!
//! Steam does not expose a documented general-purpose chat bot audio API.
//! This launches an isolated Chromium profile and the experimental web-chat bridge.

use std::path::Path;
use std::process::Stdio;

use tokio::process::{Child, Command};

use crate::{setup, Error};

/// Starts the optional Steam process. Dropping the child terminates the bridge.
pub fn start(config: &setup::SteamConfig, app_dir: &Path) -> Result<Child, Error> {
    let node = which::which("node").map_err(|error| {
        format!("Steam music needs Node.js 22 or newer on PATH ({error}). Discord music can still run without it.")
    })?;
    let version_output = std::process::Command::new(&node).arg("--version").output()?;
    if !version_output.status.success() {
        return Err("Could not check the Node.js version required by Steam music.".into());
    }
    let version = String::from_utf8_lossy(&version_output.stdout).trim().to_string();
    let major = version
        .trim_start_matches('v')
        .split('.')
        .next()
        .and_then(|part| part.parse::<u32>().ok())
        .ok_or_else(|| format!("Could not read the Node.js version: {version}"))?;
    if major < 22 {
        return Err(format!(
            "Steam music needs Node.js 22 or newer; found {version}. Discord music can still run."
        )
        .into());
    }

    let script = app_dir.join("steam_bridge.mjs");
    std::fs::write(&script, include_str!("../steam_bridge.mjs"))?;

    let profile = app_dir.join("steam-profile");
    std::fs::create_dir_all(&profile)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&profile, std::fs::Permissions::from_mode(0o700))?;
    }

    let mut command = Command::new(node);
    command
        .arg("--no-warnings")
        .arg(&script)
        .arg("--group")
        .arg(&config.group_name)
        .arg("--channel")
        .arg(&config.voice_channel_name)
        .arg("--profile")
        .arg(&profile)
        .arg("--volume")
        .arg(config.volume.to_string())
        .env("PATH", &setup::tools().path)
        .env("MUSICBOT_YTDLP", &setup::tools().ytdlp)
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .kill_on_drop(true);

    if let Some(cookies) = &setup::tools().cookies {
        command.env("MUSICBOT_COOKIES", cookies);
    }
    if let Some(chrome) = &config.chrome_path {
        command.arg("--chrome").arg(chrome);
    }

    Ok(command.spawn()?)
}