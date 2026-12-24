//! Mercan Music Bot (YouTube / SoundCloud).

mod commands;
mod i18n;
mod player;
mod prefix;
mod setup;
mod source;
mod steam;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serenity::all::{ClientBuilder, CreateAllowedMentions, FullEvent, GatewayIntents, GuildId};
use songbird::SerenityInit;

use crate::i18n::Language;
use crate::player::Players;

/// How long to stay after everyone has left the channel.
const ALONE_TIMEOUT: Duration = Duration::from_secs(60);

/// View Channels, Send Messages, Embed Links, Connect and Speak.
const INVITE_PERMISSIONS: u64 = 3_165_184;
static INVITE_SHOWN: AtomicBool = AtomicBool::new(false);

const HELP: &str = "\
Mercan Music Bot
A Discord music bot for YouTube and SoundCloud.

Usage: mercan-music-bot [--licenses] [--version] [--help]\nOn startup, choose English or Turkish (ENTER = English), then choose Discord or Steam (Linux).

Files next to the program (created on first run):
  config.env   your bot token
  tools/       yt-dlp, ffmpeg and deno
  prefixes.json  the command letter of each server (see m!key)

Set MUSICBOT_HOME to keep these files in another folder.";

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Context<'a> = poise::Context<'a, Data, Error>;

pub struct Data {
    pub players: Arc<Players>,
    pub prefixes: Arc<prefix::Prefixes>,
    pub language: Language,
}

/// Each server has its own command letter (see `m!key`), so the prefix is looked up per message.
type PrefixFuture<'a> = std::pin::Pin<
    Box<
        dyn std::future::Future<Output = Result<Option<std::borrow::Cow<'static, str>>, Error>>
            + Send
            + 'a,
    >,
>;

fn command_prefix(ctx: poise::PartialContext<'_, Data, Error>) -> PrefixFuture<'_> {
    Box::pin(async move {
        let letter = ctx.framework.user_data.prefixes.get(ctx.guild_id);
        Ok(Some(format!("{letter}!").into()))
    })
}

/// Replies with a plain explanation when someone lacks a permission; other errors use poise's default.
async fn on_command_error(error: poise::FrameworkError<'_, Data, Error>) {
    if let poise::FrameworkError::MissingUserPermissions { ctx, .. } = &error {
        let message = ctx.data().language.text(
            "🔒 This command needs the **Manage Server** permission in this server. It belongs to your role, not to the bot. Ask the server owner or an admin to grant it, or to run the command for you.",
            "🔒 Bu komut için sunucuda **Sunucuyu Yönet** izni gerekiyor. Bu izin bota değil, senin kullanıcı rolüne aittir. Sunucu sahibinden veya yöneticiden bu izni vermesini ya da komutu senin yerine çalıştırmasını iste.",
        );
        let _ = ctx.say(message).await;
        return;
    }
    if let Err(e) = poise::builtins::on_error(error).await {
        tracing::warn!("could not report an error: {e}");
    }
}

/// True if there is no other human in the bot's channel.
fn is_alone(ctx: &serenity::all::Context, guild: GuildId) -> bool {
    let bot = ctx.cache.current_user().id;
    let Some(g) = ctx.cache.guild(guild) else {
        return false;
    };
    let Some(channel) = g.voice_states.get(&bot).and_then(|v| v.channel_id) else {
        return false;
    };
    !g.voice_states.values().any(|v| {
        v.channel_id == Some(channel)
            && v.user_id != bot
            && !g.members.get(&v.user_id).is_some_and(|m| m.user.bot)
    })
}

async fn on_event(
    ctx: &serenity::all::Context,
    event: &FullEvent,
    data: &Data,
) -> Result<(), Error> {
    match event {
        FullEvent::Ready { data_about_bot } => {
            tracing::info!("Logged in as {}", data_about_bot.user.name);
            if !INVITE_SHOWN.swap(true, Ordering::SeqCst) {
                println!(
                    "\n{}",
                    data.language.text(
                        "The bot is online. Press Ctrl+C to stop it.",
                        "Bot çevrimiçi. Durdurmak için Ctrl+C tuşlarına bas."
                    )
                );
                println!(
                    "{}",
                    data.language.text(
                        "To add it to a server, open this link:",
                        "Bota sunucuna eklemek için şu bağlantıyı aç:"
                    )
                );
                println!(
                    "https://discord.com/oauth2/authorize?client_id={}&permissions={INVITE_PERMISSIONS}&scope=bot\n",
                    data_about_bot.user.id
                );
            }
        }
        FullEvent::VoiceStateUpdate { new, .. } => {
            let Some(guild) = new.guild_id else {
                return Ok(());
            };
            let Some(manager) = songbird::get(ctx).await else {
                return Ok(());
            };
            let bot = ctx.cache.current_user().id;

            // Clear the queue if the bot was disconnected.
            if new.user_id == bot && new.channel_id.is_none() {
                let still_out = ctx
                    .cache
                    .guild(guild)
                    .is_some_and(|g| !g.voice_states.contains_key(&bot));
                if still_out {
                    data.players.close(&manager, guild).await;
                }
            } else if is_alone(ctx, guild) {
                let ctx = ctx.clone();
                let players = data.players.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(ALONE_TIMEOUT).await;
                    if is_alone(&ctx, guild) {
                        players.close(&manager, guild).await;
                    }
                });
            }
        }
        _ => {}
    }
    Ok(())
}

async fn run_bot(token: String, language: Language) -> Result<(), Error> {
    // YouTube changes often; keep our own yt-dlp current while the bot runs.
    tokio::spawn(async {
        loop {
            tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
            setup::update_ytdlp().await;
        }
    });

    let framework = poise::Framework::builder()
        .options(poise::FrameworkOptions {
            commands: vec![
                commands::play(),
                commands::skip(),
                commands::pause(),
                commands::resume(),
                commands::queue(),
                commands::volume(),
                commands::repeat(),
                commands::stop(),
                commands::leave(),
                commands::key(),
                commands::help(),
            ],
            prefix_options: poise::PrefixFrameworkOptions {
                dynamic_prefix: Some(command_prefix),
                ..Default::default()
            },
            // Song titles containing things like @everyone must not ping anyone.
            allowed_mentions: Some(CreateAllowedMentions::new()),
            on_error: |error| Box::pin(on_command_error(error)),
            event_handler: |fw, event| Box::pin(on_event(fw.serenity_context, event, fw.user_data)),
            ..Default::default()
        })
        .setup(move |ctx, _ready, _framework| {
            Box::pin(async move {
                // Older versions used slash commands; this removes them from Discord.
                let none: Vec<poise::Command<Data, Error>> = Vec::new();
                if let Err(e) = poise::builtins::register_globally(ctx, &none).await {
                    tracing::warn!("Could not remove old slash commands: {e}");
                }
                Ok(Data {
                    players: Arc::default(),
                    prefixes: Arc::new(prefix::Prefixes::load(&setup::app_dir()?)),
                    language,
                })
            })
        })
        .build();

    let mut client = ClientBuilder::new(
        token,
        GatewayIntents::non_privileged() | GatewayIntents::MESSAGE_CONTENT,
    )
    .framework(framework)
    .register_songbird()
    .await?;
    client.start().await?;
    Ok(())
}

fn select_language() -> Result<Language, Error> {
    println!("\nSelect language / Dil seçin:");
    println!("  [1] English (default)");
    println!("  [2] Türkçe");
    print!("Language / Dil [English]: ");
    use std::io::Write as _;
    let _ = std::io::stdout().flush();
    let mut input = String::new();
    std::io::stdin().read_line(&mut input)?;
    Ok(Language::from_input(&input))
}

fn real_main() -> Result<(), Error> {
    match std::env::args().nth(1).as_deref() {
        Some("--licenses") => {
            // Not print!: it would panic when the output is piped into `head` or `less`.
            let _ = std::io::Write::write_all(
                &mut std::io::stdout(),
                include_str!("../THIRD_PARTY_LICENSES.md").as_bytes(),
            );
            return Ok(());
        }
        Some("--version") => {
            println!("Mercan Music Bot {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("--help" | "-h") => {
            println!("{HELP}");
            return Ok(());
        }
        _ => {}
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn,mercan_music_bot=info".into()),
        )
        .init();

    let dir = setup::app_dir()?;
    let language = select_language()?;
    println!("Mercan Music Bot");
    println!("\n{}", language.text("Choose platform:", "Platform seç:"));
    println!(
        "  [1] {}",
        language.text("Discord (existing bot)", "Discord (mevcut bot)")
    );
    #[cfg(target_os = "linux")]
    println!("  [2] {}", language.text("Steam (Linux)", "Steam (Linux)"));
    print!(
        "{}",
        language.text("Select platform [1]: ", "Platform seç [1]: ")
    );
    use std::io::Write as _;
    let _ = std::io::stdout().flush();
    let mut platform = String::new();
    std::io::stdin().read_line(&mut platform)?;
    if platform.trim() == "2" {
        #[cfg(target_os = "linux")]
        {
            return tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?
                .block_on(steam::run(&dir, language));
        }
        #[cfg(not(target_os = "linux"))]
        {
            return Err(language
                .text(
                    "Steam mode is currently available only in the Linux prototype.",
                    "Steam modu şu anda yalnızca Linux prototipinde kullanılabilir.",
                )
                .into());
        }
    }
    let token = setup::load_token(&dir, language)?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(setup::ensure_tools(&dir, language))?;

    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(run_bot(token, language))
        .map_err(|e| {
            format!(
                "{}\n\n{}",
                e,
                language.text(
                    "If the problem is the token, delete config.env (next to the program) and start again to enter a new one. If it mentions intents, enable MESSAGE CONTENT INTENT on the Bot page at https://discord.com/developers/applications and save.",
                    "Sorun token ile ilgiliyse programın yanındaki config.env dosyasını silip yeniden başlat ve yeni token gir. Hata intents ile ilgiliyse https://discord.com/developers/applications adresinde Bot sekmesinden MESSAGE CONTENT INTENT iznini açıp kaydet."
                )
            )
            .into()
        })
}

fn main() {
    if let Err(e) = real_main() {
        eprintln!("\nError: {e}");
        // Keep the window open when the program was started by double-clicking.
        #[cfg(windows)]
        {
            eprintln!("\nPress Enter to close this window...");
            let _ = std::io::stdin().read_line(&mut String::new());
        }
        std::process::exit(1);
    }
}
