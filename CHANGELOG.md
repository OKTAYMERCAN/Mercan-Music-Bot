## What's new in v0.2.0

Mercan Music Bot now supports both Discord music playback and a Linux-only Steam group voice mode.

### Features
- Added **Steam music mode (Linux beta)**, allowing music playback in Steam group voice rooms through a dedicated PipeWire/PulseAudio virtual microphone.
- Added Steam chat controls using the familiar `m!` command prefix, including play, skip, pause, resume, queue, volume, loop, stop, leave, key and help commands.
- Added a startup choice between Discord and Steam modes.
- Added English and Turkish interface languages.
- Added per-server Discord command-prefix customization with `m!key`.
- Added a persistent command-prefix setting for Steam mode.
- Added automatic detection of compatible system installations of yt-dlp, FFmpeg and Deno.

### Improvements
- Reworked helper-tool setup to reuse compatible programs already available on the system and offer app-local downloads only when a required tool is missing or incompatible.
- Improved YouTube and SoundCloud source handling and the audio playback pipeline.
- Improved setup prompts, command responses and permission-related messages.
- Added clearer Steam audio setup checks and reporting for the local 48 kHz stereo audio output.
- Kept Steam browser data in a dedicated application profile and use only the official Chromium executable bundled in the application's `chromium/` directory.
- Added automated cross-platform build jobs for Linux, Windows, Apple Silicon macOS and Intel macOS.
- Added a release safeguard that prevents publication unless all four platform packages are present and all platform build jobs succeed.

### Fixes
- Improved validation and selection of helper programs before they are used.
- Improved error reporting for source lookup and audio-tool setup.
- Improved handling of Steam playback controls and virtual audio output.

### Removed
- Removed Ungoogled Chromium support. Steam mode now expects the official Chromium build in the application's `chromium/` directory.

### Downloads
- `mercan-music-bot-linux-x86_64.tar.gz`: Linux 64-bit
- `mercan-music-bot-windows-x86_64.zip`: Windows 64-bit
- `mercan-music-bot-macos-arm64.tar.gz`: macOS on Apple Silicon
- `mercan-music-bot-macos-x86_64.tar.gz`: macOS on Intel

### Notes
- Steam mode is **Linux-only and beta** in this release. Discord mode remains the cross-platform mode.
- Steam sign-in is completed manually in the bundled Chromium browser. The application does not ask for or store the Steam password.
- Steam audio uses PipeWire/PulseAudio and a dedicated virtual microphone. It does not capture the physical microphone.
- The Windows and macOS packages are cross-compiled by GitHub Actions. Successful compilation does not by itself mean that those builds have been manually tested on physical Windows or macOS systems.
- macOS Intel is compiled and packaged; the current workflow skips its test step.
- Every release includes a `SHA256SUMS.txt` file and the SHA-256 checksum list below. Verify the checksum before running a downloaded package.
