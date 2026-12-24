# 🎵 Mercan Music Bot

![Language](https://img.shields.io/badge/language-Rust-orange.svg)
![Platform](https://img.shields.io/badge/platform-Linux%20%7C%20Windows%20%7C%20macOS-darkred.svg)
![Setup](https://img.shields.io/badge/setup-automatic-brightgreen.svg)

**Mercan Music Bot** is a Rust music bot with Discord support and a Linux Steam mode. It plays YouTube and SoundCloud audio and is controlled with chat commands that start with `m!`. At startup, choose English or Turkish; pressing ENTER selects English. Discord keeps its existing voice path. Steam mode uses a dedicated Chromium profile and an isolated PipeWire virtual microphone so only the bot's music output is sent into a Steam group voice room.

## 🚀 Key Features

* ✅ **One program:** `mercan-music-bot` (`mercan-music-bot.exe` on Windows). Everything else is created next to it on the first start.
* ✅ **Asks for the token:** If `config.env` is missing, the program explains where to get a token, asks for it and saves it. On Linux and macOS the file is private to your user. A pasted `Bot ` prefix or quotes are removed, and text that is not a token is refused.
* ✅ **Helper tool detection:** The bot first checks `PATH` for compatible yt-dlp, FFmpeg and Deno installations. Compatible system tools are reused; only missing or incompatible tools trigger a download prompt and are placed in the app-local `tools/` folder. Each selected tool is checked before use.
* ✅ **Stays current:** The app-local yt-dlp copy checks for updates on startup and every 24 hours. A compatible system yt-dlp is used as installed and is not modified.
* ✅ **Discord chat commands:** `m!play`, `m!skip`, `m!pause`, `m!resume`, `m!queue`, `m!volume`, `m!loop`, `m!stop`, `m!leave`, `m!key` and `m!help`. The letter in front of the `!` can be changed per server. One queue per server, up to 100 songs.
* 🧪 **Steam mode (Linux beta):** Launches a Chromium executable placed in the app's own `chromium/` folder, watches the selected Steam group text channel through Chromium DevTools, and routes FFmpeg audio into a dedicated 48 kHz stereo PipeWire/PulseAudio virtual microphone. The microphone is remapped only from the bot's private null-sink monitor; the app does not capture the physical microphone or desktop playback. Steam login stays in the isolated browser profile; the app never asks for a Steam password.
* 🌐 **English and Turkish interface:** Choose the language on startup. ENTER keeps English as the default; choose option `2` for Turkish. The selection applies to the startup prompts, setup prompts, and bot command replies.
* ✅ **Prints the invite link:** When the bot is online it shows the link to add it to a server, so you do not have to build one by hand.
* ✅ **Current Discord voice:** Built on [songbird](https://github.com/serenity-rs/songbird), which supports Discord's end-to-end encrypted voice (DAVE).
* ✅ **Careful by default:** Only YouTube and SoundCloud addresses are accepted. Song titles can never ping `@everyone`. The bot leaves when everyone has left the channel (after 60 seconds) or when nothing has played for 5 minutes. Only people in the bot's voice channel can control it.
* ✅ **Self-contained:** The Opus audio library is built into the program, so it does not depend on what is installed on the computer.
* ✅ **Credits built in:** All third-party licenses are listed in `THIRD_PARTY_LICENSES.md` and with `mercan-music-bot --licenses`.

## 💻 Usage

[!NOTE] Build it once (below), then start the program in the `dist` folder: double-click `mercan-music-bot.exe` on Windows, or run `./mercan-music-bot` on Linux and macOS.

1. Create the bot at https://discord.com/developers/applications: **New Application** → **Bot** tab → **Reset Token**, and copy the token. On the same page switch on **Message Content Intent** (under Privileged Gateway Intents) and click Save, because the bot reads the messages that start with `m!`.
2. Start `mercan-music-bot`. Choose the interface language first (`ENTER` = English, `2` = Turkish), then choose Discord or Steam. Paste the Discord token when asked. If compatible helper tools are already installed, no tool download is needed; otherwise review the listed downloads and answer `Y` to install the missing tools.
3. When it says the bot is online, open the link it prints to add the bot to your server.
4. Join a voice channel and type `m!play <song name or link>` in a text channel.

### Steam mode (Linux beta)

1. Put an official Linux Chromium build in a folder named `chromium/` beside the executable. The executable must be named `chrome` or `chromium`. The app uses only this bundled official Chromium copy; it will not fall back to a system browser, Flatpak or Snap.
2. Make sure PipeWire with `pipewire-pulse` and `pactl` is running. On common distributions, `pactl` is provided by `pulseaudio-utils` or `libpulse` tools.
3. Start the program and choose `[2] Steam`. The app checks system tools first. It asks before downloading only the missing or incompatible yt-dlp, FFmpeg or Deno binaries into `tools/`. On Linux, the selected FFmpeg must expose both the `pcm_f32le` encoder and a `pulse` output device; Steam mode checks these before opening the chat.
4. In the opened browser, sign in with a separate Steam account intended for the bot. Steam Guard is completed directly in the browser. Open the target Steam group chat, select its text channel, and manually join the group's voice room.
5. In Steam voice settings choose `Mercan_Steam_Microphone` as the **input**. Do not choose your physical microphone or any `Monitor of ...` device. Set Steam's **output** to your real headphones/speakers, not `Mercan_Music_Output` / `MercanMusicSink`; otherwise other people's Steam voice playback may be routed back into the bot-only microphone. This input is sourced only from `MercanMusicSink.monitor`; the app creates no loopback from your physical mic or the desktop output. Do not route other apps into `Mercan_Music_Output`. Return to the terminal and press ENTER. Keep the selected group text channel open while the bot runs.
6. Type commands such as `m!play <song or URL>` in that group text channel. The Steam prefix is saved in `data/steam/command-prefix.txt`; use `m!key c` to change it to `c!`.
7. The bot path selects yt-dlp's best available audio format, decodes it and resamples it to 48 kHz stereo 32-bit floating-point PCM (`pcm_f32le`) for the isolated virtual sink. It does not apply loudness normalization or another lossy encode in this local path. The terminal prints the source URL, codec, bitrate, sample rate, channel count and format ID when the source provides them, then shows the local PCM output format. The local PCM stream is 3,072 kbit/s uncompressed (32 bits × 48,000 samples × 2 channels); this is not the bitrate sent over Steam. Adjust music level with `m!volume 80` (any value from 0 to 100; default 100%). If Steam exposes noise suppression, echo cancellation or automatic microphone gain controls, disable speech-focused processing for music; these filters can make music sound muffled or pump in volume. Steam then applies its own WebRTC/Opus voice encoding; the exact encoded uplink bitrate is not visible to this local application, so this is not lossless end-to-end audio.

Steam mode commands mirror the Discord command names: `play`/`p`, `skip`/`next`/`s`, `pause`, `resume`, `queue`/`q`, `volume`/`vol`, `loop`, `stop`, `leave`/`dc`, `key`/`prefix`, and `help`. `leave` stops playback but does not remotely leave the Steam voice room; leave that room in Steam yourself. Everyone who can write in the selected group text channel can currently issue bot commands, so use a private group or a dedicated bot account.

Steam data is kept under `data/steam/`: Chromium's separate profile (including its Steam session) and the saved command prefix. The app does not read, request or store the Steam password; Chromium itself stores its session in that profile. Updating Chromium is manual: replace the `chromium/` folder with the new build. The app does not update that browser.

**Steam mode is Linux-only and remains beta.** Steam's web interface can change its internal page structure; if its chat layout changes, message detection or sending may need an update. The bot must be tested with a real Steam group chat, voice room, PipeWire session and the exact Chromium build on the target machine before relying on it.

| Command | Description |
|---|---|
| `m!play` | Play a song by name or link (`m!p` works too) |
| `m!skip` | Skip the current song |
| `m!pause` | Pause |
| `m!resume` | Resume |
| `m!queue` | Show the queue |
| `m!volume` | Set the volume (0-100), or show it without a number. Starts at 100 |
| `m!loop` | Repeat the current song |
| `m!stop` | Stop and clear the queue |
| `m!leave` | Leave the voice channel |
| `m!key <letter>` | Change the letter that starts the commands in this server (needs Manage Server). After `m!key c` the commands are `c!play`, `c!skip` and so on, and `m!` stops working. Forgot it? Mention the bot: `@bot key m` |
| `m!help` | List the commands (shows your current letter) |

**Files next to the program:** `config.env` holds your token (delete it to enter a new one) `tools/` holds the downloaded programs, and `prefixes.json` holds the command letter of each server. Set the `MUSICBOT_HOME` variable to keep them in another folder. Set `RUST_LOG` to `info,songbird=debug` for detailed logs.

### 📥 Where the helper programs come from

On startup the bot first checks whether compatible versions are already available on the system `PATH`. It asks before downloading only tools that are missing or incompatible, and shows the exact address of each required file. Downloaded fallback copies come from GitHub:

| Program | What it does | Source |
| --- | --- | --- |
| yt-dlp | Finds the song and downloads its audio | Official releases of [yt-dlp/yt-dlp](https://github.com/yt-dlp/yt-dlp) |
| Deno | Runs the JavaScript that YouTube needs | Official releases of [denoland/deno](https://github.com/denoland/deno) |
| FFmpeg | Converts the audio for Discord and routes Steam audio to the virtual microphone (Linux builds need PulseAudio output support) | Windows and Linux: [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds) (LGPL builds). macOS: [eugeneware/ffmpeg-static](https://github.com/eugeneware/ffmpeg-static). FFmpeg itself publishes only source code, so these are community builds |

If you answer `n`, put the missing or compatible replacement executable files in the application's `tools/` folder yourself and restart. A compatible system executable on `PATH` is used automatically; an incompatible one is skipped.

### 🔐 Check your download

Every release lists the SHA-256 checksum of each file, both in the release notes and in the `SHA256SUMS.txt` file. Compare it with your download before you run it. If the numbers differ, do not run the file.

* Linux: `sha256sum -c SHA256SUMS.txt --ignore-missing`
* macOS: `shasum -a 256 mercan-music-bot-macos-arm64.tar.gz` and compare by eye
* Windows (PowerShell): `Get-FileHash mercan-music-bot-windows-x86_64.zip`

### 🔧 Some videos do not play

* **Update first.** If the bot selected a system `yt-dlp`, update it with your distribution's package manager; the app does not modify system installations. If it selected the app-local `tools/yt-dlp` fallback, the bot checks for updates on startup and every 24 hours.
* **Age-restricted videos and "confirm you're not a bot".** YouTube only plays these to a signed-in browser. Export your YouTube cookies in Netscape format as `cookies.txt` (for example with the "Get cookies.txt LOCALLY" browser extension) and put the file next to the program. Use a **separate throwaway Google account**, not your everyday one, because YouTube can restrict accounts that are used this way. Treat `cookies.txt` like a password and never share or commit it.
* **Private, members-only, removed or country-blocked videos** cannot be played. The bot says which of these it is.
* The bot sends the reason to the chat when it can; the full yt-dlp message is always in the console.

Notes: The program is **developed and tested on Linux**: the token prompt, the downloads of all three helper programs and the audio conversion were run for real. The Windows and macOS code paths are written but have **not been tested yet**. The connection to Discord's servers and playing in a real voice channel have not been tested live yet either. YouTube's Terms of Service do not allow extracting audio this way, so keep the bot for private use with friends and do not run it as a public or paid service.

## 🛠️ Build

You need Rust 1.89 or newer, CMake and a C/C++ compiler. They are only needed to build.

**Windows** (Command Prompt, then restart the computer):

```
winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
winget install Rustlang.Rustup
winget install Kitware.CMake
rustup default stable
```

**Arch / CachyOS:** `sudo pacman -Syu --needed base-devel cmake rustup && rustup default stable`

**Ubuntu / Debian / Mint:** `sudo apt install build-essential pkg-config cmake curl`, then install Rust from https://rustup.rs

**Fedora:** `sudo dnf install gcc gcc-c++ make pkgconf cmake curl`, then install Rust from https://rustup.rs

**macOS** ([Homebrew](https://brew.sh)): `xcode-select --install && brew install cmake rustup`, add `$(brew --prefix rustup)/bin` to your `PATH`, then `rustup default stable`

Then build:

```
build.bat         # Windows (double-click works too)
bash build.sh     # Linux and macOS
```

The result is the `dist` folder with the program and `THIRD_PARTY_LICENSES.md`. You can copy it anywhere. Plain `cargo build --release` and `cargo test --release` work as well. After changing dependencies, regenerate the credits with `python3 scripts/generate_licenses.py`.

## 🚀 Future Roadmap

* Expand Steam support to Windows and macOS only after the Linux Steam workflow has been tested and approved.
* Add an optional Steam user allowlist for group-chat command permissions.

## 📄 License

Copyright (C) 2026 Oktay Mercan https://github.com/OKTAYMERCAN/Mercan-Discord-Music-Bot

Licensed under the GNU General Public License v3.0, see [LICENSE](LICENSE). The libraries and programs this bot uses keep their own licenses, listed in [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).

---
Written, tested and documented together with **Claude (Sonnet 5.5)**, an AI assistant by Anthropic, and OKTAY MERCAN.



### Steam audio format and helper tools (Linux)

Steam mode checks `PATH` first for compatible `yt-dlp`, `ffmpeg`, and `deno` executables. It reuses compatible system installations and offers to download only missing or incompatible tools into the application's `tools/` directory. On Linux, the selected FFmpeg must provide the `pcm_f32le` encoder and PulseAudio (`pulse`) output. `pactl` and PipeWire remain operating-system audio services and must be installed by the Linux distribution.

The Steam music path outputs 32-bit floating-point PCM (`pcm_f32le` / `float32le`), 48 kHz, stereo into the private `MercanMusicSink` and its remapped microphone source. The pipeline does not apply loudness normalization or lossy encoding before Steam. The console reports the source stream's codec, bitrate, sample rate, channel count, container and format ID when yt-dlp exposes them, followed by the local PCM output parameters. Steam applies WebRTC/Opus voice encoding after the local virtual-microphone output; the app cannot read its exact encoded uplink bitrate.

The default virtual sink and microphone gain is 100%. Use the Steam chat `volume 0-100` command to lower or restore the music level. Chat command monitoring processes messages from all visible members of the selected group channel, not only messages sent by the bot account.
