//! One queue per server.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serenity::all::{ChannelId, CreateAllowedMentions, CreateMessage, GuildId, Http};
use songbird::events::{Event, EventContext, EventHandler, TrackEvent};
use songbird::tracks::{Track, TrackHandle};
use songbird::Songbird;
use tokio::sync::{mpsc, Notify};

use crate::source::{audio_input, Song};

/// How long to stay connected with an empty queue.
const IDLE_TIMEOUT: Duration = Duration::from_secs(300);
pub const QUEUE_LIMIT: usize = 100;

#[derive(Default)]
pub struct State {
    pub queue: VecDeque<Song>,
    pub current: Option<Song>,
    pub track: Option<TrackHandle>,
    pub volume: f32,
    pub repeat: bool,
    pub skipped: bool,
}

pub struct Player {
    state: Mutex<State>,
    pub added: Notify,
    closed: AtomicBool,
}

impl Player {
    fn new() -> Self {
        Self {
            state: Mutex::new(State {
                volume: 1.0,
                ..State::default()
            }),
            added: Notify::new(),
            closed: AtomicBool::new(false),
        }
    }

    /// Do not hold this lock across an .await.
    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn skip(&self) {
        let mut s = self.state();
        s.skipped = true;
        if let Some(track) = &s.track {
            let _ = track.stop();
        }
    }

    fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.state().queue.clear();
        self.skip();
        self.added.notify_one();
    }
}

/// A server's player. Joining and leaving happen while this lock is held.
pub type Slot = Arc<tokio::sync::Mutex<Option<Arc<Player>>>>;

#[derive(Default)]
pub struct Players(Mutex<HashMap<GuildId, Slot>>);

impl Players {
    pub fn slot(&self, guild: GuildId) -> Slot {
        let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
        map.entry(guild).or_default().clone()
    }

    pub async fn get(&self, guild: GuildId) -> Option<Arc<Player>> {
        self.slot(guild).lock().await.clone()
    }

    pub async fn close(&self, manager: &Songbird, guild: GuildId) {
        let slot = self.slot(guild);
        let mut content = slot.lock().await;
        if let Some(player) = content.take() {
            player.close();
        }
        let _ = manager.remove(guild).await;
    }
}

struct Finished(mpsc::UnboundedSender<()>);

#[serenity::async_trait]
impl EventHandler for Finished {
    async fn act(&self, _: &EventContext<'_>) -> Option<Event> {
        let _ = self.0.send(());
        None
    }
}

async fn say(http: &Http, channel: ChannelId, text: String) {
    let message = CreateMessage::new()
        .content(text)
        .allowed_mentions(CreateAllowedMentions::new());
    if let Err(e) = channel.send_message(http, message).await {
        tracing::warn!("Could not send message: {e}");
    }
}

/// Creates a player and starts its playback loop.
pub fn spawn(
    players: Arc<Players>,
    manager: Arc<Songbird>,
    http: Arc<Http>,
    guild: GuildId,
    channel: ChannelId,
) -> Arc<Player> {
    let player = Arc::new(Player::new());
    tokio::spawn(run(player.clone(), players, manager, http, guild, channel));
    player
}

async fn run(
    player: Arc<Player>,
    players: Arc<Players>,
    manager: Arc<Songbird>,
    http: Arc<Http>,
    guild: GuildId,
    channel: ChannelId,
) {
    let mut previous = None;
    while !player.closed.load(Ordering::SeqCst) {
        let next = {
            let mut s = player.state();
            let song = s.queue.pop_front();
            s.current = song.clone();
            s.skipped = false;
            song
        };

        let Some(song) = next else {
            if tokio::time::timeout(IDLE_TIMEOUT, player.added.notified())
                .await
                .is_err()
            {
                let slot = players.slot(guild);
                let mut content = slot.lock().await;
                // A song may have been added while we were waiting.
                if player.state().queue.is_empty() {
                    if content.as_ref().is_some_and(|p| Arc::ptr_eq(p, &player)) {
                        *content = None;
                        let _ = manager.remove(guild).await;
                    }
                    return;
                }
            }
            continue;
        };

        let input = match audio_input(&song).await {
            Ok(input) => input,
            Err(e) => {
                tracing::error!("Could not play {}: {e}", song.url);
                let reason: String = e.to_string().chars().take(300).collect();
                say(
                    &http,
                    channel,
                    format!("❌ Could not play **{}**: {reason}", song.title),
                )
                .await;
                player.state().current = None;
                continue;
            }
        };

        let Some(call) = manager.get(guild) else {
            break;
        };
        let (tx, mut rx) = mpsc::unbounded_channel();

        let track = {
            let mut call = call.lock().await;
            let mut s = player.state();
            if s.skipped || player.closed.load(Ordering::SeqCst) {
                s.current = None;
                continue;
            }
            let track = call.play(Track::from(input).volume(s.volume));
            s.track = Some(track.clone());
            track
        };

        // If this fails the track already ended; dropping tx makes recv() return.
        let _ = track.add_event(Event::Track(TrackEvent::End), Finished(tx.clone()));
        let _ = track.add_event(Event::Track(TrackEvent::Error), Finished(tx));

        let ready = track.make_playable_async().await;
        let skipped = player.state().skipped;
        match &ready {
            Ok(()) => {
                if previous != Some(song.id) {
                    let text = format!(
                        "🎶 Now playing: **{}** (requested by {})",
                        song.title, song.requester
                    );
                    say(&http, channel, text).await;
                }
                previous = Some(song.id);
                rx.recv().await;
            }
            Err(e) if !skipped => {
                tracing::error!("Playback error {}: {e}", song.url);
                say(
                    &http,
                    channel,
                    format!("❌ Could not play **{}**.", song.title),
                )
                .await;
            }
            Err(_) => {}
        }

        let mut s = player.state();
        s.track = None;
        s.current = None;
        if ready.is_ok() && s.repeat && !s.skipped {
            s.queue.push_front(song);
        }
    }
}
