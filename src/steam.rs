//! Linux Steam mode. Steam login remains inside an isolated Chromium profile;
//! the Rust process never reads or stores the Steam password.

use std::collections::VecDeque;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio::sync::{Mutex, Notify};
use tokio::time::Instant;
use tokio_tungstenite::{connect_async, tungstenite::Message, MaybeTlsStream, WebSocketStream};

use crate::i18n::Language;
use crate::source::{find_song, pulse_process, Song};
use crate::{prefix, setup, Error};

const STEAM_CHAT_URL: &str = "https://steamcommunity.com/chat/";
const SINK_NAME: &str = "MercanMusicSink";
const MIC_SOURCE_NAME: &str = "MercanSteamMic";
const MAX_QUEUE: usize = 100;
const CDP_PORT_FIRST: u16 = 9223;
const CDP_PORT_LAST: u16 = 9232;

type CdpSocket = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct AudioDevices {
    loaded_modules: Vec<String>,
}

impl Drop for AudioDevices {
    fn drop(&mut self) {
        for id in self.loaded_modules.iter().rev() {
            let _ = Command::new("pactl").args(["unload-module", id]).status();
        }
    }
}

struct SteamMessage {
    text: String,
    author: String,
}

struct CdpClient {
    socket: CdpSocket,
    next_id: u64,
}

impl CdpClient {
    async fn connect(websocket_url: &str) -> Result<Self, Error> {
        let (socket, _) = connect_async(websocket_url).await?;
        Ok(Self { socket, next_id: 1 })
    }

    async fn call(&mut self, method: &str, params: Value) -> Result<Value, Error> {
        let id = self.next_id;
        self.next_id += 1;
        let request = json!({"id": id, "method": method, "params": params});
        self.socket
            .send(Message::Text(request.to_string().into()))
            .await?;

        loop {
            let frame = tokio::time::timeout(Duration::from_secs(15), self.socket.next())
                .await
                .map_err(|_| format!("Chromium DevTools timed out while running {method}"))?
                .ok_or("Chromium DevTools connection closed")??;

            match frame {
                Message::Text(text) => {
                    let body = text.to_string();
                    let response: Value = serde_json::from_str(&body)?;

                    if response.get("id").and_then(Value::as_u64) == Some(id) {
                        if let Some(error) = response.get("error") {
                            return Err(format!("Chromium DevTools {method}: {error}").into());
                        }

                        return Ok(response.get("result").cloned().unwrap_or(Value::Null));
                    }
                }
                Message::Close(_) => return Err("Chromium DevTools connection closed".into()),
                _ => {}
            }
        }
    }

    async fn evaluate(&mut self, expression: &str) -> Result<Value, Error> {
        let result = self
            .call(
                "Runtime.evaluate",
                json!({
                    "expression": expression,
                    "returnByValue": true,
                    "awaitPromise": true,
                    "userGesture": true
                }),
            )
            .await?;

        if let Some(exception) = result.get("exceptionDetails") {
            return Err(format!("Steam page script failed: {exception}").into());
        }

        Ok(result
            .get("result")
            .and_then(|r| r.get("value"))
            .cloned()
            .unwrap_or(Value::Null))
    }

    async fn install_message_monitor(&mut self, language: Language) -> Result<(), Error> {
        let installed = self.evaluate(MESSAGE_MONITOR_JS).await?;

        if installed.as_bool() == Some(true) {
            println!(
                "{}",
                language.text(
                    "Steam chat monitor is ready.",
                    "Steam sohbet izleyicisi hazır."
                )
            );
            Ok(())
        } else {
            Err(language
                .text(
                    "Could not install the Steam chat monitor in Chromium.",
                    "Steam sohbet izleyicisi Chromium içine yüklenemedi.",
                )
                .into())
        }
    }

    async fn read_new_messages(&mut self, language: Language) -> Result<Vec<SteamMessage>, Error> {
        let value = self
            .evaluate("window.__mercanDrain ? window.__mercanDrain() : null")
            .await?;

        if value.is_null() {
            self.install_message_monitor(language).await?;
            return Ok(Vec::new());
        }

        let messages = value.as_array().ok_or(language.text(
            "Steam chat monitor returned an invalid message list.",
            "Steam sohbet izleyicisi geçersiz bir mesaj listesi döndürdü.",
        ))?;

        Ok(messages
            .iter()
            .filter_map(|entry| {
                Some(SteamMessage {
                    text: entry.get("text")?.as_str()?.trim().to_string(),
                    author: entry
                        .get("author")
                        .and_then(Value::as_str)
                        .unwrap_or("Steam user")
                        .to_string(),
                })
            })
            .filter(|message| !message.text.is_empty())
            .collect())
    }

    async fn send_chat_message(&mut self, text: &str, language: Language) -> Result<(), Error> {
        let focused = self
            .evaluate(SEND_FOCUS_JS)
            .await?
            .as_bool()
            .unwrap_or(false);

        if !focused {
            return Err(language
            .text(
                "Steam chat input was not found. Keep the target group text channel open.",
                "Steam sohbet yazma alanı bulunamadı. Hedef grup sohbetinin metin kanalını açık tut.",
            )
            .into());
        }

        self.call("Input.insertText", json!({"text": text})).await?;

        self.call(
            "Input.dispatchKeyEvent",
            json!({
                "type": "keyDown",
                "key": "Enter",
                "code": "Enter",
                "windowsVirtualKeyCode": 13
            }),
        )
        .await?;

        self.call(
            "Input.dispatchKeyEvent",
            json!({
                "type": "keyUp",
                "key": "Enter",
                "code": "Enter",
                "windowsVirtualKeyCode": 13
            }),
        )
        .await?;

        Ok(())
    }
}

const MESSAGE_MONITOR_JS: &str = r#"(() => {
try {
const commandRegex =
/^[\p{L}]!\s*(?:play|p)\s+(.{2,})$/iu;

const otherCommandRegex =
/^[\p{L}]!\s*(?:skip|next|s|pause|resume|queue|q|volume|vol|loop|stop|leave|disconnect|dc|key|prefix|help|commands)(?:\s|$)/iu;

const playRegex = /^[\p{L}]!\s*(?:play|p)\s+/iu;

const messageSelector =
'[data-message-id], [data-chat-entry], [class*="message" i], [class*="chatentry" i], [class*="chat_message" i]';

const composerSelector =
'textarea, input, [contenteditable="true"], [role="textbox"]';

const supportedLink = (href) => {
try {
const host = new URL(href, location.href).hostname.toLowerCase();

return host === 'youtu.be' ||
host === 'youtube.com' ||
host.endsWith('.youtube.com') ||
host === 'soundcloud.com' ||
host.endsWith('.soundcloud.com');
} catch (_) {
return false;
}
};

const visible = (node) => {
if (!node || !node.getBoundingClientRect) return false;

const rect = node.getBoundingClientRect();
const style = getComputedStyle(node);

return rect.width > 0 &&
rect.height > 0 &&
style.display !== 'none' &&
style.visibility !== 'hidden';
};

// Never inspect the chat composer or anything inside it.
const isComposer = (node) => {
let current = node?.nodeType === 1
? node
: node?.parentElement;

for (
    let depth = 0;
depth < 12 && current && current !== document.body;
depth++, current = current.parentElement
) {
if (current.matches?.(composerSelector)) return true;

const cls = typeof current.className === 'string'
? current.className.toLowerCase()
: '';

if (
    /(composer|chat.?input|message.?input|input.?area|text.?entry|entry.?input)/i.test(cls)
    ) {
    return true;
}
}

return false;
};

const textOf = (node) => {
return (node?.innerText || node?.textContent || '').trim();
};

const extractCommand = (node) => {
if (!node || isComposer(node)) return null;
if (!visible(node)) return null;

const text = textOf(node);

if (!text || text.length > 900) return null;

const lines = text
.split(/\r?\n/)
.map(line => line.trim())
.filter(line =>
commandRegex.test(line) ||
otherCommandRegex.test(line)
);

if (lines.length !== 1) return null;

return lines[0];
};

const supportedMessageNode = (node) => {
if (!node || node.nodeType !== 1) return false;
if (isComposer(node)) return false;

if (
    node.hasAttribute('data-message-id') ||
    node.hasAttribute('data-chat-entry')
    ) {
    return true;
}

const cls = typeof node.className === 'string'
? node.className.toLowerCase()
: '';

if (
    /(history|container|viewport|scroll|conversation|thread|composer)/i.test(cls)
    ) {
    return false;
}

return /(message|chatentry|chat_entry|chat-message|chat_message)/i.test(cls);
};

const findMessageCandidate = (start) => {
let current = start?.nodeType === 1
? start
: start?.parentElement;

let best = null;
let bestMessage = null;

for (
    let depth = 0;
depth < 12 &&
current &&
current !== document.body;
depth++, current = current.parentElement
) {
if (isComposer(current)) return null;

const line = extractCommand(current);

if (line) {
    best = {
    node: current,
line
};

if (supportedMessageNode(current)) {
    bestMessage = best;
    }
    }

    if (textOf(current).length > 900) break;

    if (bestMessage) {
        const parent = current.parentElement;

        if (!parent || extractCommand(parent) !== bestMessage.line) {
            return bestMessage;
            }
            }
            }

            return bestMessage || best;
            };

            const findMessageCandidates = (root) => {
            const nodes = new Set();

            if (root?.nodeType === 1) {
                nodes.add(root);

                for (const node of root.querySelectorAll?.(
                    'div, span, p, li, article, [role="listitem"], [data-message-id], [data-chat-entry]'
                    ) || []) {
                    nodes.add(node);
                }
                }

                const candidates = [];

                for (const node of nodes) {
                    if (isComposer(node)) continue;

                    const line = extractCommand(node);
                    if (!line) continue;

                    const candidate = findMessageCandidate(node);
                    if (!candidate) continue;

                    candidates.push(candidate);
                    }

                    // Keep only the smallest matching message node.
                    return candidates.filter(candidate =>
                    !candidates.some(other =>
                    other.node !== candidate.node &&
                    candidate.node.contains(other.node) &&
                    other.line === candidate.line
                    )
                    );
                    };

                    const findLink = (node) => {
                    const anchors = Array.from(
                        node.querySelectorAll?.('a[href]') || []
                        );

                        if (node.matches?.('a[href]')) {
                            anchors.unshift(node);
                            }

                            const link = anchors
                            .filter(anchor => supportedLink(anchor.href))
                            .pop();

                            return link ? link.href : null;
                            };

                            const addLinkToCommand = (candidate) => {
                            let line = candidate.line;

                            if (
                                playRegex.test(line) &&
                                !/(?:https?:\/\/|www\.|youtu\.be|youtube\.com|soundcloud\.com)/i.test(line)
                                ) {
                                const href = findLink(candidate.node);

                            if (href) {
                                line = `${line} ${href}`;
                                }
                                }

                                return line;
                                };

                                const authorFor = (node) => {
                                let current = node;

                                for (
                                    let depth = 0;
                                depth < 7 &&
                                current &&
                                current !== document.body;
                                depth++, current = current.parentElement
                                ) {
                                const direct =
                                current.getAttribute('data-author') ||
                                current.getAttribute('data-sender');

                                if (direct && direct.length < 120) return direct;

                                const name = current.querySelector?.(
                                    '[class*="persona" i], [class*="sender" i], [class*="author" i], [data-author]'
                                    );

                                    const value =
                                    name?.getAttribute('data-author') ||
                                    name?.innerText?.trim();

                                    if (value && value.length < 120) return value;
                                    }

                                    return 'Steam user';
                                    };

                                    const messageIdFor = (node) => {
                                    let current = node;

                                    for (
                                        let depth = 0;
                                    depth < 8 &&
                                    current &&
                                    current !== document.body;
                                    depth++, current = current.parentElement
                                    ) {
                                    const id =
                                    current.getAttribute('data-message-id') ||
                                    current.getAttribute('data-chat-entry');

                                    if (id) return id;
                                    }

                                    return '';
                                    };

                                    const atNewestEnd = (node) => {
                                    let current = node.parentElement;

                                    for (
                                        let depth = 0;
                                    depth < 12 &&
                                    current &&
                                    current !== document.body;
                                    depth++, current = current.parentElement
                                    ) {
                                    const style = getComputedStyle(current);

                                    const scrollable =
                                    /(auto|scroll)/.test(style.overflowY) &&
                                    current.scrollHeight > current.clientHeight + 40;

                                    if (!scrollable || current.clientHeight < 80) continue;

                                    const remaining =
                                    current.scrollHeight -
                                    current.clientHeight -
                                    current.scrollTop;

                                    if (remaining > Math.max(180, current.clientHeight * 0.2)) {
                                        return false;
                                        }

                                        const messageRect = node.getBoundingClientRect();
                                        const scrollRect = current.getBoundingClientRect();

                                        // A newly loaded old message at the top of history must not be treated
                                        // as a new command even when the scrollbar happens to be near the end.
                                        return messageRect.bottom >= scrollRect.bottom -
                                        Math.max(260, current.clientHeight * 0.4);
                                        }

                                        const rect = node.getBoundingClientRect();

                                        return rect.bottom >= window.innerHeight - 260 &&
                                        rect.top < window.innerHeight + 120;
                                        };

                                        window.__mercanNodeIds = new WeakMap();
                                        window.__mercanNextNodeId = 1;
                                        window.__mercanSeen = new Set();
                                        window.__mercanRecentCommands = new Map();
                                        window.__mercanQueue = [];
                                        window.__mercanReady = false;

                                        const keyFor = (node, line) => {
                                        const messageId = messageIdFor(node);

                                        if (messageId) return `message:${messageId}`;

                                        let id = window.__mercanNodeIds.get(node);

                                        if (!id) {
                                            id = window.__mercanNextNodeId++;
                                            window.__mercanNodeIds.set(node, id);
                                            }

                                            return `node:${id}:${line}`;
                                            };

                                            const remember = (candidate) => {
                                            const key = keyFor(candidate.node, candidate.line);

                                            window.__mercanSeen.add(key);

                                            if (window.__mercanSeen.size > 8000) {
                                                window.__mercanSeen = new Set(
                                                    Array.from(window.__mercanSeen).slice(-4000)
                                                    );
                                                    }

                                                    return key;
                                                    };

                                                    // Ignore a command if the same text was just processed from another
                                                    // duplicate DOM node.
                                                    const isRecentlyProcessed = (author, line) => {
                                                    const key = `${author}:${line}`;
                                                    const now = Date.now();
                                                    const last = window.__mercanRecentCommands.get(key);

                                                    window.__mercanRecentCommands.set(key, now);

                                                    for (const [oldKey, timestamp] of window.__mercanRecentCommands) {
                                                        if (now - timestamp > 30000) {
                                                            window.__mercanRecentCommands.delete(oldKey);
                                                            }
                                                            }

                                                            return last !== undefined && now - last < 30000;
                                                            };

                                                            const seedHistory = () => {
                                                            const candidates = findMessageCandidates(document.body);

                                                            for (const candidate of candidates) {
                                                                remember(candidate);
                                                                }

                                                                console.log(
                                                                    '[Mercan] Existing Steam history ignored:',
candidates.length
);
};

const pendingTimers = new WeakMap();

const scheduleCandidate = (candidate) => {
const node = candidate.node;

if (!window.__mercanReady || isComposer(node)) return;

const oldTimer = pendingTimers.get(node);
if (oldTimer) clearTimeout(oldTimer);

const expectedLine = candidate.line;

// Wait until the message text has stopped changing.
const timer = setTimeout(() => {
if (!node.isConnected || isComposer(node)) return;

const currentLine = extractCommand(node);

// The content changed while the user was typing or while Steam
// was still rendering the message. Wait for the next mutation.
if (!currentLine || currentLine !== expectedLine) return;

const finalCandidate = {
node,
line: addLinkToCommand({
node,
line: currentLine
})
};

const key = keyFor(node, finalCandidate.line);

if (window.__mercanSeen.has(key)) return;

if (!atNewestEnd(node)) {
    remember(finalCandidate);
    return;
    }

    const author = authorFor(node);

    remember(finalCandidate);

    if (isRecentlyProcessed(author, finalCandidate.line)) return;

    window.__mercanQueue.push({
    text: finalCandidate.line,
author
});

console.log(
    '[Mercan] New Steam command:',
finalCandidate.line
);
}, 1100);

pendingTimers.set(node, timer);
};

const processAddedNode = (added) => {
if (!added || isComposer(added)) return;

const candidates = findMessageCandidates(added);

if (candidates.length > 1) {
    // Batch insertion means history/pagination, not a single new message.
    for (const candidate of candidates) {
        remember(candidate);
        }

        console.log(
            '[Mercan] Historical batch ignored:',
candidates.length
);

return;
}

if (candidates.length === 1) {
    scheduleCandidate(candidates[0]);
    return;
    }

    const fallback = findMessageCandidate(added);

    if (fallback && !isComposer(fallback.node)) {
        scheduleCandidate({
        node: fallback.node,
line: addLinkToCommand(fallback)
});
}
};

const startedAt = Date.now();
let lastMutationAt = startedAt;

const observer = new MutationObserver(records => {
if (!window.__mercanReady) {
    lastMutationAt = Date.now();
    return;
    }

    for (const record of records) {
        // Ignore live edits in the message composer.
        if (isComposer(record.target)) continue;

        if (record.type === 'characterData') {
            const candidate = findMessageCandidate(record.target);

            if (candidate) {
                scheduleCandidate({
                node: candidate.node,
line: addLinkToCommand(candidate)
});
}
}

// Do not scan the entire record.target: it may be the full chat
// history and contain old commands.
for (const added of record.addedNodes || []) {
    processAddedNode(added);
    }
    }
    });

    observer.observe(document.body, {
    subtree: true,
childList: true,
characterData: true
});

// Wait for Steam's initial history to settle before accepting commands.
const readyTimer = setInterval(() => {
const now = Date.now();

const minimumWaitPassed = now - startedAt >= 4000;
const historyIsQuiet = now - lastMutationAt >= 1800;
const maximumWaitPassed = now - startedAt >= 20000;

if (
    minimumWaitPassed &&
    (historyIsQuiet || maximumWaitPassed)
    ) {
    clearInterval(readyTimer);

seedHistory();
window.__mercanReady = true;

console.log('[Mercan] Steam chat monitor is ready.');
}
}, 250);

window.__mercanDrain = () => {
const result = window.__mercanQueue;
window.__mercanQueue = [];
return result;
};

return true;
} catch (error) {
console.error('[Mercan] Steam chat monitor failed:', error);
return false;
}
})()"#;

const SEND_FOCUS_JS: &str = r#"(() => {
    const visible = e => {
    const r = e.getBoundingClientRect();
    const s = getComputedStyle(e);

    return r.width > 0 &&
    r.height > 0 &&
    s.visibility !== 'hidden' &&
    s.display !== 'none' &&
    !e.disabled;
    };

    const items = Array
    .from(document.querySelectorAll(
        'textarea, input[type="text"], input:not([type]), [contenteditable], [role="textbox"]'
        ))
        .filter(visible);

        const score = e => {
        const label = (
            (e.getAttribute('placeholder') || '') +
            ' ' +
            (e.getAttribute('aria-label') || '') +
            ' ' +
            (e.className || '')
            ).toLowerCase();

            const r = e.getBoundingClientRect();

            return (/(message|chat|compose)/.test(label) ? 1000 : 0) +
            r.bottom +
            Math.min(r.width, 1000) / 10;
            };

            items.sort((a, b) => score(b) - score(a));

            if (!items.length) return false;

            items[0].focus();

            return document.activeElement === items[0];
            })()"#;

struct PlayerState {
    queue: VecDeque<Song>,
    current: Option<Song>,
    current_pid: Option<u32>,
    volume: u8,
    repeat: bool,
    paused: bool,
    prefix: char,
}

struct SteamPlayer {
    state: Mutex<PlayerState>,
    wake: Notify,
    interrupt: Notify,
    skip_requested: AtomicBool,
    shutting_down: AtomicBool,
    next_song_id: AtomicU64,
}

impl SteamPlayer {
    fn new(prefix_letter: char) -> Self {
        Self {
            state: Mutex::new(PlayerState {
                queue: VecDeque::new(),
                current: None,
                current_pid: None,
                volume: 100,
                repeat: false,
                paused: false,
                prefix: prefix_letter,
            }),
            wake: Notify::new(),
            interrupt: Notify::new(),
            skip_requested: AtomicBool::new(false),
            shutting_down: AtomicBool::new(false),
            next_song_id: AtomicU64::new(1),
        }
    }

    fn request_skip(&self) {
        self.skip_requested.store(true, Ordering::SeqCst);
        self.interrupt.notify_one();
    }

    fn request_shutdown(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        self.request_skip();
        self.wake.notify_one();
    }
}

pub async fn run(app_dir: &Path, language: Language) -> Result<(), Error> {
    println!(
        "\n{}",
        language.text(
            "Mercan Music Bot — Steam mode (Linux)",
            "Mercan Music Bot — Steam modu (Linux)"
        )
    );

    let browser = find_bundled_chromium(app_dir).ok_or(language.text(
                    "Chromium was not found. Put the official Linux Chromium executable in ./chromium/ (for example chromium/chrome). The app will not use a system browser.",
                                                                                 "Chromium bulunamadı. Resmî Linux Chromium çalıştırılabilir dosyasını ./chromium/ klasörüne koy (ör. chromium/chrome). Program sistem tarayıcısını kullanmaz.",
                ))?;

    setup::ensure_tools(app_dir, language).await?;
    verify_ffmpeg_pulse_support(language).await?;

    let steam_dir = app_dir.join("data").join("steam");
    let profile = steam_dir.join("browser-profile");

    std::fs::create_dir_all(&steam_dir)?;
    std::fs::create_dir_all(&profile)?;

    set_private_dir(&steam_dir)?;
    set_private_dir(&profile)?;

    println!(
        "{}: {}",
        language.text("Browser", "Tarayıcı"),
        browser.display()
    );

    println!(
        "{}: {}",
        language.text("Private Steam profile", "Özel Steam profili"),
        profile.display()
    );

    let audio_devices = prepare_pipewire_source(language)?;
    let port = find_devtools_port()?;

    println!(
        "\n{}",
        language.text(
            "Starting the isolated Steam browser...",
            "Yalıtılmış Steam tarayıcısı başlatılıyor..."
        )
    );

    let mut browser_child = tokio::process::Command::new(browser)
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("--remote-debugging-port={port}"))
        .arg("--remote-debugging-address=127.0.0.1")
        .arg("--remote-allow-origins=*")
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg("--new-window")
        .arg("--autoplay-policy=no-user-gesture-required")
        .arg(STEAM_CHAT_URL)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;

    println!(
        "\n{}",
        language.text(
            "Sign in to Steam in the browser.",
            "Tarayıcıda Steam hesabına giriş yap."
        )
    );

    println!(
                    "{}",
                    language.text(
                        "Open the target group chat, select its text channel, and manually join the Steam voice room.",
                        "Hedef grup sohbetini aç, metin kanalını seç ve Steam sesli odasına elle katıl."
                    )
                );

    println!(
                    "{}",
                    language.text(
                        "In Steam voice settings, select 'Mercan_Steam_Microphone' as the input device. Do not select a 'Monitor of ...' device or your physical microphone.",
                        "Steam ses ayarlarında giriş aygıtı olarak 'Mercan_Steam_Microphone' seç. 'Monitor of ...' adlı bir aygıtı veya fiziksel mikrofonunu seçme."
                    )
                );

    println!(
                    "{}",
                    language.text(
                        "Keep Steam's output device set to your real headphones/speakers, NOT 'Mercan_Music_Output' / 'MercanMusicSink'. Otherwise Steam voice playback can be sent back into the bot-only microphone.",
                        "Steam'in çıkış aygıtını gerçek kulaklığın/hoparlörün olarak bırak; 'Mercan_Music_Output' / 'MercanMusicSink' seçme. Aksi halde Steam sohbetindeki diğer kişilerin sesi tekrar bot mikrofonuna girebilir."
                    )
                );

    println!(
                    "{}",
                    language.text(
                        "This source is remapped only from the bot's private virtual sink. The app does not capture the physical microphone; do not manually route other apps into MercanMusicSink.",
                        "Bu kaynak yalnızca botun özel sanal çıkışından türetilir. Uygulama fiziksel mikrofonu yakalamaz; diğer uygulamaları elle MercanMusicSink çıkışına yönlendirme."
                    )
                );

    println!(
                    "{}",
                    language.text(
                        "When ready, return here and press ENTER. Keep this window and the selected group text channel open.",
                        "Hazır olduğunda buraya dönüp ENTER tuşuna bas. Bu pencereyi ve seçili grup metin kanalını açık bırak."
                    )
                );

    tokio::task::spawn_blocking(|| {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line)
    })
    .await??;

    println!(
        "{}",
        language.text(
            "Waiting for the Steam chat connection...",
            "Steam sohbet bağlantısı bekleniyor..."
        )
    );

    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(5))
        .build()?;

    let websocket_url = wait_for_chat_target(&http, port, &mut browser_child, language).await?;

    let mut cdp = CdpClient::connect(&websocket_url).await?;
    cdp.install_message_monitor(language).await?;

    let prefix_file = steam_dir.join("command-prefix.txt");
    let prefix_letter = load_prefix(&prefix_file);
    let player = Arc::new(SteamPlayer::new(prefix_letter));
    let playback_task = tokio::spawn(playback_loop(player.clone(), language));

    println!(
        "\n{}",
        language.text("Steam Music Bot is ready.", "Steam Music Bot hazır.")
    );

    println!(
        "{}: {prefix_letter}!   {}: {prefix_letter}!play <song or YouTube/SoundCloud URL>",
        language.text("Command prefix", "Komut öneki"),
        language.text("Example", "Örnek")
    );

    println!(
        "{}: play, skip, pause, resume, queue, volume, loop, stop, leave, key, help",
        language.text("Commands", "Komutlar")
    );

    println!(
        "{}\n",
        language.text(
            "Default volume: 100%. Change it with the volume command (0-100).",
            "Varsayılan ses seviyesi: %100. volume komutuyla 0-100 arasında değiştirebilirsin."
        )
    );

    println!(
        "{}\n",
        language.text(
            "To stop the bot, press Ctrl+C in this terminal.",
            "Botu durdurmak için bu terminalde Ctrl+C tuşlarına bas."
        )
    );

    let mut poll = tokio::time::interval(Duration::from_millis(700));

    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                println!("{}", language.text("Stopping Steam mode...", "Steam modu durduruluyor..."));
                break;
            }

            _ = poll.tick() => {
                if let Some(status) = browser_child.try_wait()? {
                    player.request_shutdown();

                    {
                        let mut state = player.state.lock().await;
                        state.queue.clear();
                    }

                    let _ = playback_task.await;

                    return Err(format!("The bundled Chromium browser closed (status {status}).").into());
                }

                match cdp.read_new_messages(language).await {
                    Ok(messages) => {
                        for message in messages {
                            if let Err(error) =
                                handle_chat_command(&player, &mut cdp, &prefix_file, message, language).await
                                {
                                    tracing::warn!("Steam chat command failed: {error}");
                                }
                        }
                    }

                    Err(error) => {
                        tracing::warn!(
                            "{}: {error}",
                            language.text("Steam chat monitor", "Steam sohbet izleyicisi")
                        );
                    }
                }
            }
        }
    }

    player.request_shutdown();

    {
        let mut state = player.state.lock().await;
        state.queue.clear();
    }

    let _ = playback_task.await;
    let _ = browser_child.kill().await;

    drop(cdp);
    drop(audio_devices);

    Ok(())
}

fn find_bundled_chromium(app_dir: &Path) -> Option<PathBuf> {
    let dir = app_dir.join("chromium");

    ["chrome", "chromium"]
        .iter()
        .map(|name| dir.join(name))
        .find(|path| {
            if !path.is_file() {
                return false;
            }

            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;

                std::fs::metadata(path).is_ok_and(|meta| meta.permissions().mode() & 0o111 != 0)
            }

            #[cfg(not(unix))]
            {
                true
            }
        })
}

async fn verify_ffmpeg_pulse_support(language: Language) -> Result<(), Error> {
    let output = tokio::process::Command::new(&setup::tools().ffmpeg)
        .args(["-hide_banner", "-devices"])
        .output()
        .await?;

    let devices = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    if !output.status.success() || !devices.lines().any(|line| line.contains("pulse")) {
        return Err(language
                    .text(
                        "The installed FFmpeg build has no PulseAudio output device. Replace tools/ffmpeg with a Linux FFmpeg build compiled with --enable-libpulse, then restart.",
                        "Kurulu FFmpeg sürümünde PulseAudio çıkış aygıtı yok. tools/ffmpeg dosyasını --enable-libpulse ile derlenmiş Linux FFmpeg sürümüyle değiştirip yeniden başlat.",
                    )
                    .into());
    }

    Ok(())
}

fn find_devtools_port() -> Result<u16, Error> {
    for port in CDP_PORT_FIRST..=CDP_PORT_LAST {
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)) {
            drop(listener);
            return Ok(port);
        }
    }

    Err(format!("No free local Chromium DevTools port in {CDP_PORT_FIRST}-{CDP_PORT_LAST}.").into())
}

async fn wait_for_chat_target(
    http: &reqwest::Client,
    port: u16,
    browser: &mut tokio::process::Child,
    language: Language,
) -> Result<String, Error> {
    let endpoint = format!("http://127.0.0.1:{port}/json/list");
    let deadline = Instant::now() + Duration::from_secs(120);

    loop {
        if let Some(status) = browser.try_wait()? {
            return Err(match language {
                Language::English => {
                    format!("Chromium exited before Steam chat was ready: {status}")
                }
                Language::Turkish => {
                    format!("Steam sohbeti hazır olmadan Chromium kapandı: {status}")
                }
            }
            .into());
        }

        if let Ok(response) = http.get(&endpoint).send().await {
            if let Ok(targets) = response.json::<Vec<Value>>().await {
                if let Some(url) = targets.iter().find_map(|target| {
                    let page = target.get("type").and_then(Value::as_str) == Some("page");

                    let chat = target
                        .get("url")
                        .and_then(Value::as_str)
                        .is_some_and(|url| url.contains("steamcommunity.com/chat"));

                    if page && chat {
                        target
                            .get("webSocketDebuggerUrl")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    } else {
                        None
                    }
                }) {
                    return Ok(url);
                }
            }
        }

        if Instant::now() >= deadline {
            return Err(language
                        .text(
                            "Could not find the Steam chat tab in Chromium. Make sure you are signed in and the URL steamcommunity.com/chat/ is open.",
                            "Chromium içinde Steam sohbet sekmesi bulunamadı. Giriş yaptığından ve steamcommunity.com/chat/ adresinin açık olduğundan emin ol.",
                        )
                        .into());
        }

        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

fn prepare_pipewire_source(language: Language) -> Result<AudioDevices, Error> {
    let info = Command::new("pactl")
                .arg("info")
                .output()
                .map_err(|_| {
                    language.text(
                        "pactl is missing. Install and start PipeWire's PulseAudio compatibility server (pipewire-pulse).",
                                  "pactl bulunamadı. PipeWire'ın PulseAudio uyumluluk sunucusunu (pipewire-pulse) kurup başlat.",
                    )
                })?;

    if !info.status.success() {
        return Err(language
                    .text(
                        "The PulseAudio-compatible server is unavailable. Start pipewire-pulse and try again.",
                        "PulseAudio uyumlu sunucu kullanılamıyor. pipewire-pulse hizmetini başlatıp tekrar dene.",
                    )
                    .into());
    }

    let sinks = Command::new("pactl")
        .args(["list", "short", "sinks"])
        .output()?;

    if !sinks.status.success() {
        return Err(language
            .text(
                "Could not list PipeWire/PulseAudio output devices.",
                "PipeWire/PulseAudio çıkış aygıtları listelenemedi.",
            )
            .into());
    }

    let sink_exists = String::from_utf8_lossy(&sinks.stdout)
        .lines()
        .any(|line| line.split_whitespace().nth(1) == Some(SINK_NAME));

    let modules = Command::new("pactl")
        .args(["list", "short", "modules"])
        .output()?;

    if !modules.status.success() {
        return Err(language
            .text(
                "Could not verify virtual audio module routing.",
                "Sanal ses modüllerinin yönlendirmesi doğrulanamadı.",
            )
            .into());
    }

    let module_lines: Vec<String> = String::from_utf8_lossy(&modules.stdout)
        .lines()
        .map(str::to_string)
        .collect();

    let has_our_sink_module = module_lines.iter().any(|line| {
        line.contains("module-null-sink") && line.contains("sink_name=MercanMusicSink")
    });

    let has_float32_sink_module = module_lines.iter().any(|line| {
        line.contains("module-null-sink")
            && line.contains("sink_name=MercanMusicSink")
            && line.contains("format=float32le")
    });

    if sink_exists && !has_our_sink_module {
        return Err(language
                    .text(
                        "A sink named MercanMusicSink already exists but is not the isolated null sink expected by Mercan Music Bot. Rename/remove that conflicting device, then restart.",
                        "MercanMusicSink adında bir çıkış var ancak Mercan Music Bot'un beklediği yalıtılmış null sink değil. Çakışan aygıtı yeniden adlandırıp/kaldırıp tekrar başlat.",
                    )
                    .into());
    }

    if sink_exists && !has_float32_sink_module {
        return Err(language
                    .text(
                        "An older MercanMusicSink module is still active and is not 32-bit float. Close any old bot process, then unload the stale module shown by 'pactl list short modules' and restart. The new version will not silently fall back to 16-bit audio.",
                        "Eski MercanMusicSink modülü hâlâ etkin ve 32-bit float değil. Eski bot işlemini kapat, 'pactl list short modules' çıktısında görünen eski modülü unload-module ile kaldır ve yeniden başlat. Yeni sürüm sessizce 16-bit sese geri dönmez.",
                    )
                    .into());
    }

    let mut loaded_modules = Vec::new();

    if !sink_exists {
        let id = load_module(&[
            "module-null-sink",
            "sink_name=MercanMusicSink",
            "format=float32le",
            "rate=48000",
            "channels=2",
            "channel_map=front-left,front-right",
            "sink_properties=device.description=Mercan_Music_Output",
        ])?;

        loaded_modules.push(id);
    }

    let sources = Command::new("pactl")
        .args(["list", "short", "sources"])
        .output()?;

    if !sources.status.success() {
        unload_modules(&loaded_modules);

        return Err(language
            .text(
                "Could not list PipeWire/PulseAudio microphone devices.",
                "PipeWire/PulseAudio mikrofon aygıtları listelenemedi.",
            )
            .into());
    }

    let mic_exists = String::from_utf8_lossy(&sources.stdout)
        .lines()
        .any(|line| line.split_whitespace().nth(1) == Some(MIC_SOURCE_NAME));

    let has_isolated_mic_module = module_lines.iter().any(|line| {
        line.contains("module-remap-source")
            && line.contains("source_name=MercanSteamMic")
            && line.contains("master=MercanMusicSink.monitor")
            && line.contains("format=float32le")
    });

    if mic_exists && !has_isolated_mic_module {
        unload_modules(&loaded_modules);

        return Err(language
                    .text(
                        "A source named MercanSteamMic already exists but is not mapped exclusively to MercanMusicSink.monitor. Remove that conflicting source and restart; the bot will not use an unverified microphone source.",
                        "MercanSteamMic adında bir kaynak var ancak yalnızca MercanMusicSink.monitor kaynağına bağlı değil. Çakışan kaynağı kaldırıp yeniden başlat; bot doğrulanmamış bir mikrofon kaynağını kullanmayacak.",
                    )
                    .into());
    }

    if !mic_exists {
        match load_module(&[
            "module-remap-source",
            "master=MercanMusicSink.monitor",
            "source_name=MercanSteamMic",
            "format=float32le",
            "rate=48000",
            "channels=2",
            "channel_map=front-left,front-right",
            "remix=no",
            "source_properties=device.description=Mercan_Steam_Microphone",
        ]) {
            Ok(id) => loaded_modules.push(id),
            Err(error) => {
                unload_modules(&loaded_modules);
                return Err(error);
            }
        }
    }

    let volume = Command::new("pactl")
        .args(["set-sink-volume", SINK_NAME, "100%"])
        .status()?;

    if !volume.success() {
        unload_modules(&loaded_modules);

        return Err(language
            .text(
                "Could not set the virtual audio sink volume.",
                "Sanal ses çıkışının seviyesi ayarlanamadı.",
            )
            .into());
    }

    let source_volume = Command::new("pactl")
        .args(["set-source-volume", MIC_SOURCE_NAME, "100%"])
        .status()?;

    if !source_volume.success() {
        unload_modules(&loaded_modules);

        return Err(language
            .text(
                "Could not set the virtual microphone source volume.",
                "Sanal mikrofonun giriş seviyesi ayarlanamadı.",
            )
            .into());
    }

    let source_unmuted = Command::new("pactl")
        .args(["set-source-mute", MIC_SOURCE_NAME, "0"])
        .status()?;

    if !source_unmuted.success() {
        unload_modules(&loaded_modules);

        return Err(language
            .text(
                "Could not unmute the virtual microphone source.",
                "Sanal mikrofonun sesi açılamadı.",
            )
            .into());
    }

    let pcm_description = language.text(
        "48 kHz, stereo, 32-bit floating-point PCM",
        "48 kHz, stereo, 32-bit kayan noktalı PCM",
    );

    println!(
        "{}: {SINK_NAME} ({pcm_description})",
        language.text(
            "Private bot-only output",
            "Yalnızca bota ait özel ses çıkışı"
        )
    );

    println!(
        "{}: {MIC_SOURCE_NAME} ({pcm_description})",
        language.text("Virtual microphone", "Sanal mikrofon")
    );

    println!(
                    "{}",
                    language.text(
                        "Isolation: microphone source is linked only to MercanMusicSink.monitor. No physical microphone or default desktop-audio capture/loopback is created by this app.",
                        "Yalıtım: sanal mikrofon kaynağı yalnızca MercanMusicSink.monitor çıkışına bağlıdır. Bu uygulama fiziksel mikrofonu veya masaüstü varsayılan sesini yakalayan bir loopback oluşturmaz."
                    )
                );

    Ok(AudioDevices { loaded_modules })
}

fn load_module(args: &[&str]) -> Result<String, Error> {
    let output = Command::new("pactl")
        .args(["load-module"])
        .args(args)
        .output()?;

    if !output.status.success() {
        return Err(format!(
            "Could not load {}: {}",
            args[0],
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }

    let id = String::from_utf8_lossy(&output.stdout).trim().to_string();

    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("{} returned an invalid module identifier.", args[0]).into());
    }

    Ok(id)
}

fn unload_modules(ids: &[String]) {
    for id in ids.iter().rev() {
        let _ = Command::new("pactl").args(["unload-module", id]).status();
    }
}

fn print_song_audio_details(song: &Song, language: Language) {
    let unknown = language.text("unknown", "bilinmiyor");
    let codec = song.audio.codec.as_deref().unwrap_or(unknown);
    let format_id = song.audio.format_id.as_deref().unwrap_or(unknown);
    let container = song.audio.container.as_deref().unwrap_or(unknown);

    let bitrate = song
        .audio
        .bitrate_kbps
        .map(|value| format!("{value} kbit/s"))
        .unwrap_or_else(|| {
            language
                .text("not reported by source", "kaynak tarafından bildirilmedi")
                .to_string()
        });

    let sample_rate = song
        .audio
        .sample_rate_hz
        .map(|value| format!("{value} Hz"))
        .unwrap_or_else(|| {
            language
                .text("not reported by source", "kaynak tarafından bildirilmedi")
                .to_string()
        });

    let channels = song
        .audio
        .channels
        .map(|value| value.to_string())
        .unwrap_or_else(|| unknown.to_string());

    let bit_depth = match song.audio.bit_depth {
        Some(value) if language == Language::Turkish => {
            format!("kaynak örnekleri: {value}-bit")
        }
        Some(value) => format!("{value}-bit source samples"),
        None => language
            .text(
                "compressed source; PCM bit depth not reported",
                "sıkıştırılmış kaynak; PCM bit derinliği bildirilmedi",
            )
            .to_string(),
    };

    println!(
        "  {}: {}",
        language.text("Source URL", "Kaynak bağlantısı"),
        song.url
    );

    println!(
        "  {}: {}={} | {}={} | {}={} | {}={} | {}={} | {}={} | {}",
        language.text("Source audio", "Kaynak ses"),
        language.text("codec", "kodlayıcı"),
        codec,
        language.text("bitrate", "bit hızı"),
        bitrate,
        language.text("sample rate", "örnekleme hızı"),
        sample_rate,
        language.text("channels", "kanal sayısı"),
        channels,
        language.text("container", "kapsayıcı"),
        container,
        language.text("format ID", "biçim kimliği"),
        format_id,
        bit_depth
    );

    println!(
                    "  {}: {}",
                    language.text("FFmpeg / local PCM output", "FFmpeg / yerel PCM çıkışı"),
                         language.text(
                             "PCM f32le (32-bit floating-point) | 48,000 Hz | 2 channels (stereo) | 3,072 kbit/s raw, uncompressed (local PipeWire/PulseAudio stream)",
                                       "PCM f32le (32-bit kayan noktalı) | 48.000 Hz | 2 kanal (stereo) | 3.072 kbit/s ham, sıkıştırılmamış (yerel PipeWire/PulseAudio akışı)"
                         )
                );

    println!(
                    "  {}",
                    language.text(
                        "Steam uplink: Steam applies its WebRTC/Opus voice encoding. This app cannot read the exact encoded uplink bitrate from the local audio pipeline.",
                        "Steam'e gönderim: Steam kendi WebRTC/Opus ses kodlamasını uygular. Bu uygulama yerel ses hattından kodlanmış kesin gönderim bit hızını okuyamaz."
                    )
                );
}

async fn playback_loop(player: Arc<SteamPlayer>, language: Language) {
    loop {
        if player.shutting_down.load(Ordering::SeqCst) {
            return;
        }

        player.skip_requested.store(false, Ordering::SeqCst);

        let song = {
            let mut state = player.state.lock().await;

            if let Some(song) = state.queue.pop_front() {
                state.current = Some(song.clone());
                state.current_pid = None;
                state.paused = false;
                song
            } else {
                state.current = None;
                state.current_pid = None;
                drop(state);
                player.wake.notified().await;
                continue;
            }
        };

        // Do not clear skip_requested after spawning: a skip/shutdown arriving
        // during yt-dlp/FFmpeg startup must be observed below.
        println!(
            "{}: {}",
            language.text("Now playing", "Şimdi çalıyor"),
            song.title
        );

        print_song_audio_details(&song, language);

        let mut child = match pulse_process(&song, SINK_NAME).await {
            Ok(child) => child,
            Err(error) => {
                eprintln!("Could not start '{}': {error}", song.title);

                let mut state = player.state.lock().await;
                state.current = None;
                state.current_pid = None;
                continue;
            }
        };

        if let Some(pid) = child.id() {
            player.state.lock().await.current_pid = Some(pid);
        }

        let mut skipped = false;
        let mut completed_normally = false;

        if player.shutting_down.load(Ordering::SeqCst)
            || player.skip_requested.swap(false, Ordering::SeqCst)
        {
            let _ = child.kill().await;
            let _ = child.wait().await;
            skipped = true;
        } else {
            loop {
                // End the select! scope before calling kill()/wait() again:
                // child.wait() holds a mutable borrow of the child while its future is alive.
                let wait_result = tokio::select! {
                    result = child.wait() => Some(result),
                    _ = player.interrupt.notified() => None,
                };

                if let Some(result) = wait_result {
                    match result {
                        Ok(status) if status.success() => completed_normally = true,
                        Ok(status) => {
                            eprintln!(
                                "FFmpeg exited with status {status} while playing '{}'.",
                                song.title
                            );
                        }
                        Err(error) => eprintln!("Could not wait for FFmpeg: {error}"),
                    }

                    break;
                }

                if player.skip_requested.swap(false, Ordering::SeqCst) {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    skipped = true;
                    break;
                }
            }
        }

        let mut state = player.state.lock().await;
        state.current = None;
        state.current_pid = None;
        state.paused = false;

        if state.repeat && !skipped && completed_normally {
            state.queue.push_front(song);
        }

        drop(state);

        if player.shutting_down.load(Ordering::SeqCst) {
            return;
        }
    }
}

async fn handle_chat_command(
    player: &Arc<SteamPlayer>,
    cdp: &mut CdpClient,
    prefix_file: &Path,
    message: SteamMessage,
    language: Language,
) -> Result<(), Error> {
    let (prefix_letter, id) = {
        let state = player.state.lock().await;
        (
            state.prefix,
            player.next_song_id.fetch_add(1, Ordering::SeqCst),
        )
    };

    let prefix_text = format!("{prefix_letter}!");

    let Some(command_line) = message
        .text
        .lines()
        .filter(|line| {
            line.trim_start()
                .get(..prefix_text.len())
                .is_some_and(|part| part.eq_ignore_ascii_case(&prefix_text))
        })
        .last()
    else {
        return Ok(());
    };

    let trimmed_line = command_line.trim();

    let Some(prefix_part) = trimmed_line.get(..prefix_text.len()) else {
        return Ok(());
    };

    if !prefix_part.eq_ignore_ascii_case(&prefix_text) {
        return Ok(());
    }

    let body = trimmed_line[prefix_text.len()..].trim();
    let mut parts = body.splitn(2, char::is_whitespace);

    let command = parts.next().unwrap_or("").to_lowercase();
    let argument = parts.next().unwrap_or("").trim();

    if command.is_empty() {
        return Ok(());
    }

    let author = if message.author.is_empty() {
        "Steam user"
    } else {
        &message.author
    };

    let response = match command.as_str() {
                    "play" | "p" => {
                        if argument.is_empty() {
                            Some(
                                language
                                .text(
                                    "Usage: {prefix_text}play <song name or YouTube/SoundCloud URL>",
                                    "Kullanım: {prefix_text}play <şarkı adı veya YouTube/SoundCloud bağlantısı>",
                                )
                                .replace("{prefix_text}", &prefix_text),
                            )
                        } else {
                            // Acknowledge immediately: metadata lookup happens before the song
                            // can be inserted into the queue and may take a few seconds.
                            let _ = cdp
                            .send_chat_message(
                                language.text(
                                    "Looking up the song/link...",
                                    "Şarkı/bağlantı aranıyor...",
                                ),
                                language,
                            )
                            .await;

                            tracing::info!("Steam play request from {author}: {argument}");

                            let song = find_song(argument, id, author.to_string()).await;

                            match song {
                                Err(error) => Some(match language {
                                    Language::English => format!(
                                        "Could not find that song: {}",
                                        short_error(&error.to_string())
                                    ),
                                    Language::Turkish => format!(
                                        "Şarkı bulunamadı: {}",
                                        short_error(&error.to_string())
                                    ),
                                }),

                                Ok(song) => {
                                    let title = song.title.clone();
                                    let mut state = player.state.lock().await;

                                    if state.queue.len() >= MAX_QUEUE {
                                        Some(
                                            language
                                            .text(
                                                "The music queue is full (100 songs).",
                                                  "Şarkı kuyruğu dolu (100 şarkı). ",
                                            )
                                            .trim()
                                            .to_string(),
                                        )
                                    } else {
                                        state.queue.push_back(song);
                                        player.wake.notify_one();

                                        Some(match language {
                                            Language::English => format!("Added to queue: {title}"),
                                             Language::Turkish => format!("Sıraya eklendi: {title}"),
                                        })
                                    }
                                }
                            }
                        }
                    }

                    "skip" | "next" | "s" => {
                        let has_current = player.state.lock().await.current.is_some();

                        if has_current {
                            player.request_skip();

                            Some(
                                language
                                .text(
                                    "Skipped the current song.",
                                    "Çalan şarkı atlandı.",
                                )
                                .to_string(),
                            )
                        } else {
                            Some(
                                language
                                .text(
                                    "Nothing is playing right now.",
                                    "Şu anda çalan bir şarkı yok.",
                                )
                                .to_string(),
                            )
                        }
                    }

                    "pause" => {
                        let pid = {
                            let mut state = player.state.lock().await;

                            if state.current_pid.is_some() && !state.paused {
                                state.paused = true;
                                state.current_pid
                            } else {
                                None
                            }
                        };

                        match pid {
                            Some(pid) => Some(if signal_process(pid, "-STOP").await? {
                                language
                                .text("Playback paused.", "Oynatma duraklatıldı.")
                                .to_string()
                            } else {
                                language
                                .text("Could not pause FFmpeg.", "FFmpeg duraklatılamadı.")
                                .to_string()
                            }),

                            None => Some(
                                language
                                .text(
                                    "Nothing is playing, or playback is already paused.",
                                    "Şu anda şarkı çalmıyor veya zaten duraklatılmış.",
                                )
                                .to_string(),
                            ),
                        }
                    }

                    "resume" => {
                        let pid = {
                            let mut state = player.state.lock().await;

                            if state.current_pid.is_some() && state.paused {
                                state.paused = false;
                                state.current_pid
                            } else {
                                None
                            }
                        };

                        match pid {
                            Some(pid) => Some(if signal_process(pid, "-CONT").await? {
                                language
                                .text("Playback resumed.", "Oynatma devam ediyor.")
                                .to_string()
                            } else {
                                language
                                .text("Could not resume FFmpeg.", "FFmpeg devam ettirilemedi.")
                                .to_string()
                            }),

                            None => Some(
                                language
                                .text(
                                    "Nothing is paused.",
                                    "Duraklatılmış bir şarkı yok.",
                                )
                                .to_string(),
                            ),
                        }
                    }

                    "queue" | "q" => {
                        let state = player.state.lock().await;
                        let mut lines = Vec::new();

                        if let Some(song) = &state.current {
                            lines.push(format!(
                                "{}: {}",
                                language.text("Now playing", "Şimdi çalıyor"),
                                               song.title
                            ));
                        }

                        for (index, song) in state.queue.iter().take(8).enumerate() {
                            lines.push(format!("{}. {}", index + 1, song.title));
                        }

                        if state.queue.len() > 8 {
                            lines.push(match language {
                                Language::English => {
                                    format!("... and {} more", state.queue.len() - 8)
                                }
                                Language::Turkish => {
                                    format!("... ve {} şarkı daha", state.queue.len() - 8)
                                }
                            });
                        }

                        Some(if lines.is_empty() {
                            language
                            .text("The queue is empty.", "Şarkı kuyruğu boş.")
                            .to_string()
                        } else {
                            lines.join(" | ")
                        })
                    }

                    "volume" | "vol" => {
                        let level = if argument.is_empty() {
                            None
                        } else {
                            match argument.parse::<u8>() {
                                Ok(level) if level <= 100 => Some(level),
                                _ => {
                                    return send_reply(
                                        cdp,
                                        language.text(
                                            "Volume must be a number from 0 to 100.",
                                            "Ses seviyesi 0 ile 100 arasında olmalı.",
                                        ),
                                        language,
                                    )
                                    .await;
                                }
                            }
                        };

                        let level = match level {
                            Some(level) => level,
                            None => player.state.lock().await.volume,
                        };

                        if argument.is_empty() {
                            Some(format!(
                                "{}: {level}%",
                                language.text("Volume", "Ses seviyesi")
                            ))
                        } else {
                            let volume_arg = format!("{level}%");

                            let output = tokio::process::Command::new("pactl")
                            .args(["set-sink-volume", SINK_NAME, volume_arg.as_str()])
                            .status()
                            .await?;

                            if output.success() {
                                player.state.lock().await.volume = level;

                                Some(match language {
                                    Language::English => format!("Volume set to {level}%."),
                                     Language::Turkish => {
                                         format!("Ses seviyesi %{level} olarak ayarlandı.")
                                     }
                                })
                            } else {
                                Some(
                                    language
                                    .text(
                                        "Could not change the virtual sink volume.",
                                        "Sanal ses çıkışının seviyesi değiştirilemedi.",
                                    )
                                    .to_string(),
                                )
                            }
                        }
                    }

                    "loop" => {
                        let mut state = player.state.lock().await;
                        state.repeat = !state.repeat;

                        Some(match (language, state.repeat) {
                            (Language::English, true) => "Repeat is on.".to_string(),
                             (Language::English, false) => "Repeat is off.".to_string(),
                             (Language::Turkish, true) => "Tekrar açık.".to_string(),
                             (Language::Turkish, false) => "Tekrar kapalı.".to_string(),
                        })
                    }

                    "stop" => {
                        let has_current = {
                            let mut state = player.state.lock().await;
                            state.queue.clear();
                            state.repeat = false;
                            state.current.is_some()
                        };

                        if has_current {
                            player.request_skip();
                        }

                        Some(
                            language
                            .text(
                                "Playback stopped, the queue was cleared, and repeat was turned off.",
                                "Oynatma durduruldu, şarkı kuyruğu temizlendi ve tekrar kapatıldı.",
                            )
                            .to_string(),
                        )
                    }

                    "leave" | "disconnect" | "dc" => {
                        let has_current = {
                            let mut state = player.state.lock().await;
                            state.queue.clear();
                            state.current.is_some()
                        };

                        if has_current {
                            player.request_skip();
                        }

                        Some(
                            language
                            .text(
                                "Playback stopped. The Steam voice room stays open; leave it manually in Steam.",
                                "Oynatma durduruldu. Steam sesli odası açık kalır; odadan Steam üzerinden kendin ayrıl.",
                            )
                            .to_string(),
                        )
                    }

                    "key" | "prefix" => {
                        if argument.is_empty() {
                            Some(match language {
                                Language::English => format!(
                                    "Current command prefix is {prefix_text}. Change it with {prefix_text}key <letter>."
                                ),
                                Language::Turkish => format!(
                                    "Geçerli komut öneki {prefix_text}. {prefix_text}key <harf> komutuyla değiştir."
                                ),
                            })
                        } else if let Some(letter) = prefix::parse_letter(argument) {
                            save_prefix(prefix_file, letter)?;
                            player.state.lock().await.prefix = letter;

                            Some(match language {
                                Language::English => {
                                    format!("Command prefix changed to {letter}!")
                                }
                                Language::Turkish => {
                                    format!("Komut öneki {letter}! olarak değiştirildi.")
                                }
                            })
                        } else {
                            Some(
                                language
                                .text(
                                    "Give exactly one letter, for example: m!key c.",
                                    "Tek bir harf gir; örneğin: m!key c.",
                                )
                                .to_string(),
                            )
                        }
                    }

                    "help" | "commands" => Some(match language {
                        Language::English => format!(
                            "Commands: {prefix_text}play <song/URL>, skip, pause, resume, queue, volume [0-100], loop, stop, leave, key <letter>, help."
                        ),
                        Language::Turkish => format!(
                            "Komutlar: {prefix_text}play <şarkı/URL>, skip, pause, resume, queue, volume [0-100], loop, stop, leave, key <harf>, help."
                        ),
                    }),

                    _ => Some(match language {
                        Language::English => {
                            format!("Unknown command '{command}'. Use {prefix_text}help.")
                        }
                        Language::Turkish => {
                            format!("Bilinmeyen komut '{command}'. Yardım için {prefix_text}help yaz.")
                        }
                    }),
                };

    if let Some(response) = response {
        println!("Steam chat command from {author}: {command}");
        send_reply(cdp, &response, language).await?;
    }

    Ok(())
}

async fn signal_process(pid: u32, signal: &str) -> Result<bool, Error> {
    let pid_arg = pid.to_string();

    let status = tokio::process::Command::new("kill")
        .args([signal, pid_arg.as_str()])
        .status()
        .await?;

    Ok(status.success())
}

async fn send_reply(cdp: &mut CdpClient, text: &str, language: Language) -> Result<(), Error> {
    let safe: String = text.chars().take(1800).collect();

    cdp.send_chat_message(&safe, language)
        .await
        .map_err(|error| {
            tracing::warn!("Could not send a reply to Steam chat: {error}");
            error
        })
}

fn short_error(error: &str) -> String {
    error.chars().take(250).collect()
}

fn load_prefix(file: &Path) -> char {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|value| prefix::parse_letter(value.trim()))
        .unwrap_or(prefix::DEFAULT_LETTER)
}

fn save_prefix(file: &Path, letter: char) -> Result<(), Error> {
    let temp = file.with_extension("txt.tmp");

    std::fs::write(&temp, letter.to_string())?;
    std::fs::rename(temp, file)?;

    Ok(())
}

#[cfg(unix)]
fn set_private_dir(path: &Path) -> Result<(), Error> {
    use std::os::unix::fs::PermissionsExt;

    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;

    Ok(())
}

#[cfg(not(unix))]
fn set_private_dir(_: &Path) -> Result<(), Error> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{load_prefix, save_prefix};
    use std::path::PathBuf;

    #[test]
    fn steam_prefix_is_saved_and_loaded() {
        let file = PathBuf::from(std::env::temp_dir())
            .join(format!("mercan-steam-prefix-{}.txt", std::process::id()));

        save_prefix(&file, 'c').unwrap();
        assert_eq!(load_prefix(&file), 'c');

        let _ = std::fs::remove_file(file);
    }
}
