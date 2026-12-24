#![allow(unreachable_code)]

//! Chat commands, written as `m!play`, `m!skip` and so on.

use std::sync::Arc;

use serenity::all::ChannelId;
use songbird::tracks::PlayMode;

use crate::player::{self, Player, QUEUE_LIMIT};
use crate::source::find_song;
use crate::{Context, Error};

use crate::i18n::Language;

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
        whisper(
            ctx,
            ctx.data().language.text(
                "Join a voice channel first.",
                "Önce bir ses kanalına katıl.",
            ),
        )
        .await?;
        return Ok(None);
    };
    let bot_id = ctx.framework().bot_id();
    let bot_channel = ctx
        .guild()
        .and_then(|g| g.voice_states.get(&bot_id).and_then(|v| v.channel_id));
    if bot_channel.is_some_and(|b| b != channel) {
        whisper(
            ctx,
            ctx.data().language.text(
                "You need to be in my voice channel.",
                "Benim bulunduğum ses kanalında olmalısın.",
            ),
        )
        .await?;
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
        whisper(
            ctx,
            ctx.data()
                .language
                .text("I am not playing anything.", "Şu anda bir şey çalmıyorum."),
        )
        .await?;
    }
    Ok(player)
}

/// Play a song by name, or from a YouTube/SoundCloud link
#[poise::command(prefix_command, guild_only, aliases("p"))]
pub async fn play(
    ctx: Context<'_>,
    #[description = "Song name or link / Şarkı adı veya bağlantı"]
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
            let message = match ctx.data().language {
                Language::English => format!("❌ Not found: {reason}"),
                Language::Turkish => format!("❌ Şarkı bulunamadı: {reason}"),
            };
            ctx.say(message).await?;
            return Ok(());
        }
    };
    // The user may have left while we were searching.
    let Some(voice_channel) = user_channel(ctx) else {
        ctx.say(
            ctx.data()
                .language
                .text("You left the voice channel.", "Ses kanalından ayrıldın."),
        )
        .await?;
        return Ok(());
    };

    let guild = ctx.guild_id().ok_or("Not in a server")?;
    let data = ctx.data();
    let manager = songbird::get(ctx.serenity_context())
        .await
        .ok_or("Songbird missing")?;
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
                    let message = match ctx.data().language {
                        Language::English => format!("❌ Could not join the voice channel: {e}"),
                        Language::Turkish => format!("❌ Ses kanalına katılamadım: {e}"),
                    };
                    ctx.say(message).await?;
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
            ctx.data()
                .language
                .text("The queue is full.", "Şarkı kuyruğu dolu.")
                .to_string()
        } else {
            state.queue.push_back(found);
            player.added.notify_one();
            match ctx.data().language {
                Language::English => format!("➕ Added to the queue: **{title}**"),
                Language::Turkish => format!("➕ Sıraya eklendi: **{title}**"),
            }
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
        ctx.say(ctx.data().language.text("⏭️ Skipped.", "⏭️ Şarkı atlandı."))
            .await?;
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
                ctx.say(ctx.data().language.text("⏸️ Paused.", "⏸️ Duraklatıldı."))
                    .await?;
                return Ok(());
            }
        }
        whisper(
            ctx,
            ctx.data().language.text(
                "There is nothing to pause.",
                "Duraklatılacak bir şarkı yok.",
            ),
        )
        .await?;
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
                ctx.say(ctx.data().language.text("▶️ Resumed.", "▶️ Devam ediyor."))
                    .await?;
                return Ok(());
            }
        }
        whisper(
            ctx,
            ctx.data()
                .language
                .text("Nothing is paused.", "Duraklatılmış bir şarkı yok."),
        )
        .await?;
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
            lines.push(format!(
                "🎶 {}: **{}**",
                ctx.data().language.text("Now", "Şimdi"),
                short(&song.title)
            ));
        }
        for (i, song) in state.queue.iter().take(10).enumerate() {
            lines.push(format!("{}. {}", i + 1, short(&song.title)));
        }
        if state.queue.len() > 10 {
            lines.push(match ctx.data().language {
                Language::English => format!("... and {} more", state.queue.len() - 10),
                Language::Turkish => format!("... ve {} şarkı daha", state.queue.len() - 10),
            });
        }
    }
    if lines.is_empty() {
        whisper(
            ctx,
            ctx.data()
                .language
                .text("The queue is empty.", "Şarkı kuyruğu boş."),
        )
        .await?;
    } else {
        ctx.say(lines.join("\n")).await?;
    }
    Ok(())
}

/// Set the volume (0-100), or show it when no number is given
#[poise::command(prefix_command, guild_only, aliases("vol"))]
pub async fn volume(
    ctx: Context<'_>,
    #[description = "From 0 to 100 / 0 ile 100 arasında"] level: Option<u8>,
) -> Result<(), Error> {
    let Some(player) = active_player(ctx).await? else {
        return Ok(());
    };
    let Some(level) = level else {
        let now = (player.state().volume * 100.0).round();
        ctx.say(format!(
            "🔊 {}: {now}%",
            ctx.data().language.text("Volume", "Ses seviyesi")
        ))
        .await?;
        return Ok(());
    };
    if level > 100 {
        ctx.say(ctx.data().language.text(
            "The volume goes from 0 to 100.",
            "Ses seviyesi 0 ile 100 arasında olmalı.",
        ))
        .await?;
        return Ok(());
    }
    {
        let mut state = player.state();
        state.volume = f32::from(level) / 100.0;
        if let Some(track) = &state.track {
            let _ = track.set_volume(state.volume);
        }
    }
    ctx.say(format!(
        "🔊 {}: {level}%",
        ctx.data().language.text("Volume", "Ses seviyesi")
    ))
    .await?;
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
        let message = match (ctx.data().language, on) {
            (Language::English, true) => "🔁 Loop on.",
            (Language::English, false) => "Loop off.",
            (Language::Turkish, true) => "🔁 Tekrar açık.",
            (Language::Turkish, false) => "Tekrar kapalı.",
        };
        ctx.say(message).await?;
    }
    Ok(())
}

/// Stop the music and clear the queue
#[poise::command(prefix_command, guild_only)]
pub async fn stop(ctx: Context<'_>) -> Result<(), Error> {
    if let Some(player) = active_player(ctx).await? {
        {
            let mut state = player.state();
            state.queue.clear();
            state.repeat = false;
        }
        player.skip();
        ctx.say(ctx.data().language.text(
            "⏹️ Stopped, queue cleared, and repeat turned off.",
            "⏹️ Durduruldu, şarkı kuyruğu temizlendi ve tekrar kapatıldı.",
        ))
        .await?;
    }
    Ok(())
}

/// Leave the voice channel
#[poise::command(prefix_command, guild_only, aliases("disconnect", "dc"))]
pub async fn leave(ctx: Context<'_>) -> Result<(), Error> {
    if allowed_channel(ctx).await?.is_none() {
        return Ok(());
    }
    ctx.say(ctx.data().language.text("👋 Bye.", "👋 Görüşürüz."))
        .await?;
    let guild = ctx.guild_id().ok_or("Not in a server")?;
    let manager = songbird::get(ctx.serenity_context())
        .await
        .ok_or("Songbird missing")?;
    ctx.data().players.close(&manager, guild).await;
    Ok(())
}

/// The command start for this server, for example `m!`.
fn current_prefix(ctx: Context<'_>) -> String {
    format!("{}!", ctx.data().prefixes.get(ctx.guild_id()))
}

/// Change the letter that starts the commands in this server (needs Manage Server)
#[poise::command(
    prefix_command,
    guild_only,
    required_permissions = "MANAGE_GUILD",
    aliases("prefix")
)]
pub async fn key(
    ctx: Context<'_>,
    #[description = "A single letter, for example c / Tek harf, örneğin c"] letter: Option<String>,
) -> Result<(), Error> {
    let Some(guild) = ctx.guild_id() else {
        return Ok(());
    };
    let Some(input) = letter else {
        let now = current_prefix(ctx);
        let message = match ctx.data().language {
            Language::English => format!("Commands start with `{now}` here. To change it, type `{now}key <letter>`, for example `{now}key c`."),
            Language::Turkish => format!("Komutlar burada `{now}` ile başlıyor. Değiştirmek için `{now}key <harf>` yaz; örneğin `{now}key c`."),
        };
        ctx.say(message).await?;
        return Ok(());
    };
    let Some(letter) = crate::prefix::parse_letter(&input) else {
        ctx.say(ctx.data().language.text(
            "Please give one single letter, for example `key c`.",
            "Lütfen tek bir harf gir; örneğin `key c`.",
        ))
        .await?;
        return Ok(());
    };
    if let Err(e) = ctx.data().prefixes.set(guild, letter) {
        tracing::warn!("could not save the new letter: {e}");
        ctx.say(ctx.data().language.text("❌ Could not save the new letter. Check that the bot may write to its own folder.", "❌ Yeni komut harfi kaydedilemedi. Botun kendi klasörüne yazma izni olduğunu kontrol et.")).await?;
        return Ok(());
    }
    let bot = ctx.cache().current_user().name.clone();
    let message = match ctx.data().language {
        Language::English => format!("✅ Commands now start with `{letter}!`, for example `{letter}!play`. The old prefix no longer works.\nForgot the letter? Mention the bot: `@{bot} key <letter>`."),
        Language::Turkish => format!("✅ Komutlar artık `{letter}!` ile başlıyor; örneğin `{letter}!play`. Eski önek artık çalışmıyor.\nHarfini unuttun mu? Botu etiketleyip `@{bot} key <harf>` yaz."),
    };
    ctx.say(message).await?;
    Ok(())
}

/// List the commands
#[poise::command(prefix_command, aliases("commands"))]
pub async fn help(ctx: Context<'_>) -> Result<(), Error> {
    let p = current_prefix(ctx);
    let message = match ctx.data().language {
        Language::English => format!(
            "**Commands** (start each with `{p}`)\n\
`{p}play <name or link>`: play a song (`{p}p` works too)\n\
`{p}skip`: skip the current song\n\
`{p}pause` / `{p}resume`\n\
`{p}queue`: show the queue\n\
`{p}volume [0-100]`: set or show volume (starts at 100)\n\
`{p}loop`: repeat the current song on or off\n\
`{p}stop`: stop and clear the queue\n\
`{p}leave`: leave the voice channel\n\
`{p}key <letter>`: change this server's command prefix (needs Manage Server)\n\
Forgot the prefix? Mention the bot, for example `@bot help`."
        ),
        Language::Turkish => format!(
            "**Komutlar** (her komutun başına `{p}` ekle)\n\
`{p}play <isim veya bağlantı>`: şarkı çal (`{p}p` de kullanılabilir)\n\
`{p}skip`: çalan şarkıyı atla\n\
`{p}pause` / `{p}resume`: duraklat / devam et\n\
`{p}queue`: sırayı göster\n\
`{p}volume [0-100]`: ses seviyesini ayarla veya göster (başlangıç 100)\n\
`{p}loop`: şarkıyı tekrarla / tekrarı kapat\n\
`{p}stop`: çalmayı durdur ve sırayı temizle\n\
`{p}leave`: ses kanalından ayrıl\n\
`{p}key <harf>`: bu sunucunun komut önekini değiştir (Sunucuyu Yönet izni gerekir)\n\
Öneki unuttun mu? Botu etiketle; örneğin `@bot help`."
        ),
    };
    ctx.say(message).await?;
    Ok(())
}
