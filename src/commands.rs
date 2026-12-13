//! Chat commands, written as `m!play`, `m!skip` and so on.

use std::sync::Arc;

use serenity::all::ChannelId;
use songbird::tracks::PlayMode;

use crate::player::{self, Player, QUEUE_LIMIT};
use crate::source::find_song;
use crate::{Context, Error};

/// Short reply for something that did not work.
async fn whisper(ctx: Context<'_>, text: &str) -> Result<(), Error> {
    ctx.say(text).await?;
    Ok(())
}

fn user_channel(ctx: Context<'_>) -> Option<ChannelId> {
    ctx.guild()?.voice_states.get(&ctx.author().id)?.channel_id
}

/// Is the caller in voice, and in the same channel as the bot?
async fn allowed_channel(ctx: Context<'_>) -> Result<Option<ChannelId>, Error> {
    let Some(channel) = user_channel(ctx) else {
        whisper(ctx, "Join a voice channel first.").await?;
        return Ok(None);
    };
    let bot_id = ctx.framework().bot_id();
    let bot_channel = ctx
        .guild()
        .and_then(|g| g.voice_states.get(&bot_id).and_then(|v| v.channel_id));
    if bot_channel.is_some_and(|b| b != channel) {
        whisper(ctx, "You need to be in my voice channel.").await?;
        return Ok(None);
    }
    Ok(Some(channel))
}

async fn active_player(ctx: Context<'_>) -> Result<Option<Arc<Player>>, Error> {
    if allowed_channel(ctx).await?.is_none() {
        return Ok(None);
    }
    let guild = ctx.guild_id().ok_or("Not in a server")?;
    let player = ctx.data().players.get(guild).await;
    if player.is_none() {
        whisper(ctx, "I am not playing anything.").await?;
    }
    Ok(player)
}

/// Play a song by name, or from a YouTube/SoundCloud link
#[poise::command(prefix_command, guild_only, aliases("p"))]
pub async fn play(
    ctx: Context<'_>,
    #[description = "Song name or link"]
    #[rest]
    song: String,
) -> Result<(), Error> {
    if allowed_channel(ctx).await?.is_none() {
        return Ok(());
    }
    ctx.defer().await?;

    let found = match find_song(&song, ctx.id(), ctx.author().display_name().to_string()).await {
        Ok(found) => found,
        Err(e) => {
            let reason: String = e.to_string().chars().take(300).collect();
            ctx.say(format!("❌ Not found: {reason}")).await?;
            return Ok(());
        }
    };
    // The user may have left while we were searching.
    let Some(voice_channel) = user_channel(ctx) else {
        ctx.say("You left the voice channel.").await?;
        return Ok(());
    };

    let guild = ctx.guild_id().ok_or("Not in a server")?;
    let data = ctx.data();
    let manager = songbird::get(ctx.serenity_context()).await.ok_or("Songbird missing")?;
    let title = found.title.clone();

    let reply = {
        let slot = data.players.slot(guild);
        let mut content = slot.lock().await;

        if content.is_none() {
            match manager.join(guild, voice_channel).await {
                Ok(call) => {
                    let _ = call.lock().await.deafen(true).await;
                }
                Err(e) => {
                    let _ = manager.remove(guild).await;
                    ctx.say(format!("❌ Could not join the voice channel: {e}")).await?;
                    return Ok(());
                }
            }
        }
        let player = content.get_or_insert_with(|| {
            player::spawn(
                data.players.clone(),
                manager.clone(),
                ctx.serenity_context().http.clone(),
                guild,
                ctx.channel_id(),
            )
        });
        let mut state = player.state();
        if state.queue.len() >= QUEUE_LIMIT {
            "The queue is full.".to_string()
        } else {
            state.queue.push_back(found);
            player.added.notify_one();
            format!("➕ Added to the queue: **{title}**")
        }
    };
    ctx.say(reply).await?;
    Ok(())
}

/// Skip the current song
#[poise::command(prefix_command, guild_only, aliases("next", "s"))]
pub async fn skip(ctx: Context<'_>) -> Result<(), Error> {
    if let Some(player) = active_player(ctx).await? {
        player.skip();
        ctx.say("⏭️ Skipped.").await?;
    }
    Ok(())
}

/// Pause the music
#[poise::command(prefix_command, guild_only)]
pub async fn pause(ctx: Context<'_>) -> Result<(), Error> {
    if let Some(player) = active_player(ctx).await? {
        let track = player.state().track.clone();
        if let Some(track) = track {
            if track.pause().is_ok() {
                ctx.say("⏸️ Paused.").await?;
                return Ok(());
            }
        }
        whisper(ctx, "There is nothing to pause.").await?;
    }
    Ok(())
}

/// Resume paused music
#[poise::command(prefix_command, guild_only)]
pub async fn resume(ctx: Context<'_>) -> Result<(), Error> {
    if let Some(player) = active_player(ctx).await? {
        let track = player.state().track.clone();
        if let Some(track) = track {
            let paused = matches!(track.get_info().await, Ok(i) if i.playing == PlayMode::Pause);
            if paused && track.play().is_ok() {
                ctx.say("▶️ Resumed.").await?;
                return Ok(());
            }
        }
        whisper(ctx, "Nothing is paused.").await?;
    }
    Ok(())
}

/// Show the song queue
#[poise::command(prefix_command, guild_only, aliases("q"))]
pub async fn queue(ctx: Context<'_>) -> Result<(), Error> {
    let guild = ctx.guild_id().ok_or("Not in a server")?;
    let mut lines = Vec::new();
    if let Some(player) = ctx.data().players.get(guild).await {
        let state = player.state();
        let short = |s: &str| s.chars().take(100).collect::<String>();
        if let Some(song) = &state.current {
            lines.push(format!("🎶 Now: **{}**", short(&song.title)));
        }
        for (i, song) in state.queue.iter().take(10).enumerate() {
            lines.push(format!("{}. {}", i + 1, short(&song.title)));
        }
        if state.queue.len() > 10 {
            lines.push(format!("... and {} more", state.queue.len() - 10));
        }
    }
    if lines.is_empty() {
        whisper(ctx, "The queue is empty.").await?;
    } else {
        ctx.say(lines.join("\n")).await?;
    }
    Ok(())
}

/// Set the volume (0-100), or show it when no number is given
#[poise::command(prefix_command, guild_only, aliases("vol"))]
pub async fn volume(
    ctx: Context<'_>,
    #[description = "From 0 to 100"] level: Option<u8>,
) -> Result<(), Error> {
    let Some(player) = active_player(ctx).await? else {
        return Ok(());
    };
    let Some(level) = level else {
        let now = (player.state().volume * 100.0).round();
        ctx.say(format!("🔊 Volume: {now}%")).await?;
        return Ok(());
    };
    if level > 100 {
        ctx.say("The volume goes from 0 to 100.").await?;
        return Ok(());
    }
    {
        let mut state = player.state();
        state.volume = f32::from(level) / 100.0;
        if let Some(track) = &state.track {
            let _ = track.set_volume(state.volume);
        }
    }
    ctx.say(format!("🔊 Volume: {level}%")).await?;
    Ok(())
}

/// Turn repeating the current song on or off
#[poise::command(prefix_command, guild_only, rename = "loop")]
pub async fn repeat(ctx: Context<'_>) -> Result<(), Error> {
    if let Some(player) = active_player(ctx).await? {
        let on = {
            let mut state = player.state();
            state.repeat = !state.repeat;
            state.repeat
        };
        ctx.say(if on { "🔁 Loop on." } else { "Loop off." }).await?;
    }
    Ok(())
}

/// Stop the music and clear the queue
#[poise::command(prefix_command, guild_only)]
pub async fn stop(ctx: Context<'_>) -> Result<(), Error> {
    if let Some(player) = active_player(ctx).await? {
        player.state().queue.clear();
        player.skip();
        ctx.say("⏹️ Stopped.").await?;
    }
    Ok(())
}

/// Leave the voice channel
#[poise::command(prefix_command, guild_only, aliases("disconnect", "dc"))]
pub async fn leave(ctx: Context<'_>) -> Result<(), Error> {
    if allowed_channel(ctx).await?.is_none() {
        return Ok(());
    }
    ctx.say("👋 Bye.").await?;
    let guild = ctx.guild_id().ok_or("Not in a server")?;
    let manager = songbird::get(ctx.serenity_context()).await.ok_or("Songbird missing")?;
    ctx.data().players.close(&manager, guild).await;
    Ok(())
}

/// The command start for this server, for example `m!`.
fn current_prefix(ctx: Context<'_>) -> String {
    format!("{}!", ctx.data().prefixes.get(ctx.guild_id()))
}

/// Change the letter that starts the commands in this server (needs Manage Server)
#[poise::command(prefix_command, guild_only, required_permissions = "MANAGE_GUILD", aliases("prefix"))]
pub async fn key(
    ctx: Context<'_>,
    #[description = "A single letter, for example c"] letter: Option<String>,
) -> Result<(), Error> {
    let Some(guild) = ctx.guild_id() else {
        return Ok(());
    };
    let Some(input) = letter else {
        let now = current_prefix(ctx);
        ctx.say(format!(
            "Commands start with `{now}` here. To change it, type `{now}key <letter>`, for example `{now}key c`."
        ))
        .await?;
        return Ok(());
    };
    let Some(letter) = crate::prefix::parse_letter(&input) else {
        ctx.say("Please give one single letter, for example `key c`.").await?;
        return Ok(());
    };
    if let Err(e) = ctx.data().prefixes.set(guild, letter) {
        tracing::warn!("could not save the command letter: {e}");
        ctx.say("❌ Could not save the new letter. Check that the bot may write to its own folder.").await?;
        return Ok(());
    }
    ctx.say(format!(
        "✅ Commands now start with `{letter}!`, for example `{letter}!play`. The old start no longer works.\n\
         Forgot the letter? Mention the bot instead: `@{bot} key <letter>`.",
        bot = ctx.cache().current_user().name
    ))
    .await?;
    Ok(())
}

/// List the commands
#[poise::command(prefix_command, aliases("commands"))]
pub async fn help(ctx: Context<'_>) -> Result<(), Error> {
    let p = current_prefix(ctx);
    ctx.say(format!(
        "**Commands** (start each with `{p}`)\n\
         `{p}play <name or link>`: play a song (`{p}p` works too)\n\
         `{p}skip`: skip the current song\n\
         `{p}pause` / `{p}resume`\n\
         `{p}queue`: show the queue\n\
         `{p}volume [0-100]`: set or show the volume (starts at 100)\n\
         `{p}loop`: repeat the current song on or off\n\
         `{p}stop`: stop and clear the queue\n\
         `{p}leave`: leave the voice channel\n\
         `{p}key <letter>`: change the letter in front of the `!` for this server (needs Manage Server)\n\
         \n\
         Forgot the letter? Mention the bot, for example `@bot help`."
    ))
    .await?;
    Ok(())
}
