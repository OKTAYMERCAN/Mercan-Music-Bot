## What's new in v0.1.0

First release of the Mercan Music Bot, written in Rust.

### Features
- One program: the token is asked for on first start and saved in `config.env` next to it
- Missing helper programs (yt-dlp, FFmpeg, Deno) are downloaded into a `tools/` folder after asking
- Chat commands that start with `m!`: `m!play`, `m!skip`, `m!pause`, `m!resume`, `m!queue`, `m!volume`, `m!loop`, `m!stop`, `m!leave`, `m!help`
- `m!key <letter>` changes the letter in front of the `!` for each server (for example `m!key c` makes the commands `c!play`, `c!skip`...). It needs the Manage Server permission, the choice is saved in `prefixes.json`, and mentioning the bot (`@bot key m`) always works if you forget the letter
- The volume starts at 100% and can be lowered with `m!volume`
- Needs **Message Content Intent** switched on for the bot at https://discord.com/developers/applications (the first start explains it)
- Plays YouTube and SoundCloud links or searches by song name, with one queue per server (up to 100 songs)
- Prints the invite link when the bot is online
- Supports Discord's end-to-end encrypted voice (DAVE) through songbird
- Opus is built into the program, so nothing else is needed for audio
- The bot's own yt-dlp updates itself on every start and every 24 hours
- All third-party licenses are in `THIRD_PARTY_LICENSES.md` and with `mercan-music-bot --licenses`

### Fixes
- Fixed "403 Forbidden" that stopped many YouTube videos from playing: yt-dlp now downloads the audio and passes it to FFmpeg
- The bot always uses its own up-to-date yt-dlp instead of an old system copy (set `MUSICBOT_YTDLP` to use your own)

### Improvements
- The first-start question shows what each helper program does, who makes it and the exact download address
- The program is called **Mercan Music Bot** (`mercan-music-bot` on disk)
- Every release lists the SHA-256 checksum of each file (here and in `SHA256SUMS.txt`) so you can check your download
- Optional `cookies.txt` next to the program for age-restricted videos and sign-in checks (use a throwaway account)
- Chat now says why a video cannot be played (age limit, private, members-only, country block, not started yet, rate limit)
- New "Some videos do not play" section in the README

### Downloads
- `mercan-music-bot-windows-x86_64.zip`: Windows 64-bit
- `mercan-music-bot-macos-arm64.tar.gz`: macOS on Apple silicon (M1 and newer)
- `mercan-music-bot-macos-x86_64.tar.gz`: macOS on Intel
- `mercan-music-bot-linux-x86_64.tar.gz`: Linux 64-bit

Unzip, start `mercan-music-bot` and follow the questions. The Windows and macOS builds are made automatically but have not been tested on a real computer yet.
