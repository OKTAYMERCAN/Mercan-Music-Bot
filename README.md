# 🎵 Mercan Music Bot

![Language](https://img.shields.io/badge/language-Rust-orange.svg)
![Platform](https://img.shields.io/badge/platform-Linux%20%7C%20Windows%20%7C%20macOS-darkred.svg)
![Setup](https://img.shields.io/badge/setup-automatic-brightgreen.svg)

**Mercan Music Bot** is a Rust music bot for Discord with an optional, experimental Steam group voice integration. It plays YouTube and SoundCloud audio in voice channels and is controlled with chat commands. Discord-only use stays self-contained; Steam voice additionally needs Node.js 22+ and Google Chrome or Chromium.

## 🚀 Key Features

* ✅ **One program:** `mercan-music-bot` (`mercan-music-bot.exe` on Windows). Everything else is created next to it on the first start.
* ✅ **Asks for the token:** If `config.env` is missing, the program explains where to get a token, asks for it and saves it. On Linux and macOS the file is private to your user. A pasted `Bot ` prefix or quotes are removed, and text that is not a token is refused.
* ✅ **Downloads what is missing:** yt-dlp, FFmpeg and Deno are downloaded into a `tools` folder, only after asking. FFmpeg and Deno that are already installed are used instead. yt-dlp is always the bot's own copy, because system packages are often months old and YouTube breaks old versions. Every download is started once to check that it works.
* ✅ **Stays current:** YouTube changes often, so the bot's own yt-dlp updates itself on every start and every 24 hours.
* ✅ **Chat commands:** `m!play`, `m!skip`, `m!pause`, `m!resume`, `m!queue`, `m!volume`, `m!loop`, `m!stop`, `m!leave`, `m!key` and `m!help`. The letter in front of the `!` can be changed for each server with `m!key`. The volume starts at 100%. Search by song name or paste a YouTube or SoundCloud link. One queue per server, up to 100 songs.
* ✅ **Prints the invite link:** When the bot is online it shows the link to add it to a server, so you do not have to build one by hand.
* ✅ **Current Discord voice:** Built on [songbird](https://github.com/serenity-rs/songbird), which supports Discord's end-to-end encrypted voice (DAVE).
* 🧪 **Experimental Steam group voice:** An optional browser bridge joins a configured Steam group voice channel and streams the same YouTube/SoundCloud sources. It uses a separate queue and Steam account session; Discord keeps working independently.
* ✅ **Careful by default:** Only YouTube and SoundCloud addresses are accepted. Song titles can never ping `@everyone`. The bot leaves when everyone has left the channel (after 60 seconds) or when nothing has played for 5 minutes. Only people in the bot's voice channel can control it.
* ✅ **Self-contained:** The Opus audio library is built into the program, so it does not depend on what is installed on the computer.
* ✅ **Credits built in:** All third-party licenses are listed in `THIRD_PARTY_LICENSES.md` and with `mercan-music-bot --licenses`.

## 💻 Usage

[!NOTE] Build it once (below), then start the program in the `dist` folder: double-click `mercan-music-bot.exe` on Windows, or run `./mercan-music-bot` on Linux and macOS.

1. Create the bot at https://discord.com/developers/applications: **New Application** → **Bot** tab → **Reset Token**, and copy the token. On the same page switch on **Message Content Intent** (under Privileged Gateway Intents) and click Save, because the bot reads the messages that start with `m!`.
2. Start `mercan-music-bot`. Paste the token when asked and answer `Y` to the download question (about 150 MB).
3. When it says the bot is online, open the link it prints to add the bot to your server.
4. Join a voice channel and type `m!play <song name or link>` in a text channel.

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

### 🎮 Steam group voice (optional, experimental)

Steam music is disabled unless you configure it. The Steam integration is separate from Discord and needs:

- **Node.js 22 or newer** on your PATH.
- **Google Chrome or Chromium** installed.
- A separate Steam account recommended for the bot, already invited to your Steam group and allowed to join its voice channel.

After the first Discord setup, edit `config.env` and add these settings (use the exact Steam group and voice-channel names):

```env
STEAM_GROUP_NAME="Your Steam group"
STEAM_VOICE_CHANNEL_NAME="Music"
STEAM_VOLUME=0.4
# Optional if Chrome/Chromium is not on PATH:
# STEAM_CHROME="C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe"
```

On the next start, a separate Chrome profile opens at Steam Chat. Sign in to the bot account and complete Steam Guard in that window. The session is kept in `steam-profile/`; it contains your Steam login session, so do not share or upload that folder. The bot joins the configured voice channel automatically.

In a text channel in the configured Steam group, use Steam's actual mention picker to mention the bot, followed by a command:

| Steam chat command | Description |
|---|---|
| `@Bot play <song name or link>` | Search and play a song, or add it to the queue |
| `@Bot skip` | Skip the current song |
| `@Bot pause` / `@Bot resume` | Pause or resume |
| `@Bot queue` | Show the current song and queue |
| `@Bot volume [0-100]` | Set or show Steam playback volume |
| `@Bot loop` | Toggle repeating the current song |
| `@Bot stop` | Stop playback and clear the queue |
| `@Bot leave` / `@Bot join` | Leave or rejoin the configured Steam voice channel |
| `@Bot help` | Show Steam commands |

Replace `@Bot` by selecting the logged-in bot account in Steam's mention picker; typing the text without creating a real mention will not trigger a command. Only members of the configured group can invoke these commands. The Steam bridge uses Steam's web chat internals rather than a documented public bot API; Steam can change those internals at any time, so this feature is experimental. If Node.js or Chrome is missing, the Steam feature is disabled and Discord continues to run.

**Files next to the program:** `config.env` holds your token (delete it to enter a new one) `tools/` holds the downloaded programs, and `prefixes.json` holds the command letter of each server. Set the `MUSICBOT_HOME` variable to keep them in another folder. Set `RUST_LOG` to `info,songbird=debug` for detailed logs.

### 📥 Where the helper programs come from

On the first start the bot asks before it downloads anything, and shows the exact address of each file. Everything comes from GitHub:

| Program | What it does | Source |
| --- | --- | --- |
| yt-dlp | Finds the song and downloads its audio | Official releases of [yt-dlp/yt-dlp](https://github.com/yt-dlp/yt-dlp) |
| Deno | Runs the JavaScript that YouTube needs | Official releases of [denoland/deno](https://github.com/denoland/deno) |
| FFmpeg | Converts the audio for Discord | Windows and Linux: [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds) (LGPL builds). macOS: [eugeneware/ffmpeg-static](https://github.com/eugeneware/ffmpeg-static). FFmpeg itself publishes only source code, so these are community builds |

If you would rather not download them, answer `n` and install the three programs yourself so they are on your `PATH` (yt-dlp is the exception: the bot wants its own copy in `tools/`, or the file named by `MUSICBOT_YTDLP`).

### 🔐 Check your download

Every release lists the SHA-256 checksum of each file, both in the release notes and in the `SHA256SUMS.txt` file. Compare it with your download before you run it. If the numbers differ, do not run the file.

* Linux: `sha256sum -c SHA256SUMS.txt --ignore-missing`
* macOS: `shasum -a 256 mercan-music-bot-macos-arm64.tar.gz` and compare by eye
* Windows (PowerShell): `Get-FileHash mercan-music-bot-windows-x86_64.zip`

### 🔧 Some videos do not play

* **Update first.** Restart the bot: it updates its own yt-dlp on start. Delete `tools/yt-dlp` to get a fresh copy. To use your own yt-dlp, set `MUSICBOT_YTDLP` to its path.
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

* 🎮 **Steam group voice:** Experimental support is now available; see the Steam setup section above.

## 📄 License

Copyright (C) 2026 Oktay Mercan https://github.com/OKTAYMERCAN/Mercan-Discord-Music-Bot

Licensed under the GNU General Public License v3.0, see [LICENSE](LICENSE). The libraries and programs this bot uses keep their own licenses, listed in [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).

---
Written, tested and documented together with **Claude (Sonnet 5.5)**, an AI assistant by Anthropic, and OKTAY MERCAN.
