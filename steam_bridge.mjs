#!/usr/bin/env node
// Experimental Steam group-chat voice bridge for Mercan Music Bot.
// Uses the Steam web chat UI; Steam's private UI objects may change without notice.

import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { createServer as createNetServer } from "node:net";
import { existsSync, mkdirSync, statSync } from "node:fs";
import { delimiter, join } from "node:path";
import { once } from "node:events";
import { setTimeout as delay } from "node:timers/promises";

const argv = process.argv.slice(2);
function option(name, fallback = "") {
  const index = argv.indexOf(name);
  return index >= 0 && argv[index + 1] ? argv[index + 1] : fallback;
}

const groupName = option("--group");
const voiceName = option("--channel");
const profileDir = option("--profile");
const chromeOverride = option("--chrome", process.env.STEAM_CHROME || "");
const requestedVolume = Number(option("--volume", "0.4"));
const volume = Number.isFinite(requestedVolume) ? Math.max(0, Math.min(1, requestedVolume)) : 0.4;
const ytdlp = process.env.MUSICBOT_YTDLP || "yt-dlp";
const cookies = process.env.MUSICBOT_COOKIES || "";
const searchLimit = 350;
const songStore = new Map();
const STEAM_ORIGIN = "https://steamcommunity.com";

if (!groupName || !voiceName || !profileDir) {
  console.error("Steam bridge needs --group, --channel and --profile.");
  process.exit(2);
}

function findOnPath(name) {
  const extensions = process.platform === "win32"
    ? (process.env.PATHEXT || ".EXE;.CMD;.BAT").split(";")
    : [""];
  for (const folder of (process.env.PATH || "").split(delimiter)) {
    for (const extension of extensions) {
      const candidate = join(folder, name + extension.toLowerCase());
      if (existsSync(candidate)) {
        try {
          if (statSync(candidate).isFile()) return candidate;
        } catch {}
      }
    }
  }
  return null;
}

function findChrome() {
  if (chromeOverride && existsSync(chromeOverride)) return chromeOverride;
  const names = process.platform === "win32"
    ? ["chrome", "chromium"]
    : process.platform === "darwin"
      ? ["Google Chrome", "Chromium"]
      : ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser"];
  for (const name of names) {
    const candidate = findOnPath(name);
    if (candidate) return candidate;
  }
  const candidates = process.platform === "win32"
    ? [
        "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
        "C:\\Program Files (x86)\\Google\\Chrome\\Application\\chrome.exe",
        "C:\\Program Files\\Chromium\\Application\\chrome.exe"
      ]
    : process.platform === "darwin"
      ? [
          "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
          "/Applications/Chromium.app/Contents/MacOS/Chromium"
        ]
      : ["/usr/bin/google-chrome", "/usr/bin/chromium", "/usr/bin/chromium-browser"];
  return candidates.find(existsSync) || null;
}

function commonYtDlpArgs() {
  const args = [
    "--no-playlist", "--no-warnings", "--encoding", "utf-8",
    "--use-extractors", "youtube.*,soundcloud.*",
    "--js-runtimes", "deno", "--js-runtimes", "node"
  ];
  if (cookies && existsSync(cookies)) args.push("--cookies", cookies);
  return args;
}

function safeUrlOrSearch(query) {
  const value = query.trim();
  if (!value) throw new Error("Bir şarkı adı veya YouTube/SoundCloud bağlantısı yaz.");
  if (value.length > searchLimit) throw new Error("Arama metni çok uzun.");
  if (/^https?:\/\//i.test(value)) {
    let parsed;
    try { parsed = new URL(value); } catch { throw new Error("Geçersiz bağlantı."); }
    const host = parsed.hostname.toLowerCase();
    const allowed = [
      "youtube.com", "www.youtube.com", "music.youtube.com", "m.youtube.com",
      "youtu.be", "soundcloud.com", "www.soundcloud.com", "m.soundcloud.com"
    ];
    if (!allowed.includes(host)) {
      throw new Error("Yalnızca YouTube ve SoundCloud bağlantıları destekleniyor.");
    }
    return value;
  }
  return "ytsearch1:" + value;
}

function runYtDlp(args, timeoutMs = 60000) {
  return new Promise((resolve, reject) => {
    const child = spawn(ytdlp, args, { stdio: ["ignore", "pipe", "pipe"], windowsHide: true });
    let stdout = "";
    let stderr = "";
    let timedOut = false;
    const timer = setTimeout(() => {
      timedOut = true;
      child.kill();
    }, timeoutMs);
    child.stdout.setEncoding("utf8");
    child.stderr.setEncoding("utf8");
    child.stdout.on("data", chunk => { stdout += chunk; });
    child.stderr.on("data", chunk => {
      stderr += chunk;
      if (stderr.length > 16000) stderr = stderr.slice(-16000);
    });
    child.on("error", error => {
      clearTimeout(timer);
      reject(error);
    });
    child.on("close", code => {
      clearTimeout(timer);
      if (timedOut) return reject(new Error("yt-dlp zaman aşımına uğradı."));
      if (code !== 0) return reject(new Error(stderr.trim().slice(-900) || "yt-dlp aramayı tamamlayamadı."));
      resolve(stdout);
    });
  });
}

function json(res, status, value) {
  res.writeHead(status, {
    "Content-Type": "application/json; charset=utf-8",
    "Access-Control-Allow-Origin": STEAM_ORIGIN,
    "Vary": "Origin",
    "Access-Control-Allow-Methods": "GET, OPTIONS",
    "Access-Control-Allow-Headers": "Content-Type",
    "Access-Control-Allow-Private-Network": "true",
    "Cache-Control": "no-store"
  });
  res.end(JSON.stringify(value));
}

async function handleRequest(req, res) {
  // This local server is intentionally callable only by the Steam web client.
  if (req.headers.origin !== STEAM_ORIGIN) {
    res.writeHead(403, { "Cache-Control": "no-store" });
    return res.end("Forbidden");
  }

  if (req.method === "OPTIONS") {
    res.writeHead(204, {
      "Access-Control-Allow-Origin": STEAM_ORIGIN,
      "Vary": "Origin",
      "Access-Control-Allow-Methods": "GET, OPTIONS",
      "Access-Control-Allow-Headers": "Content-Type",
      "Access-Control-Allow-Private-Network": "true"
    });
    return res.end();
  }

  const url = new URL(req.url || "/", "http://127.0.0.1");
  if (req.method !== "GET") return json(res, 405, { error: "Method not allowed" });

  if (url.pathname === "/resolve") {
    try {
      const query = safeUrlOrSearch(url.searchParams.get("q") || "");
      const args = [...commonYtDlpArgs(), "-J", "--skip-download", "--", query];
      const output = await runYtDlp(args);
      let info = JSON.parse(output);
      if (Array.isArray(info.entries)) info = info.entries.find(item => item && !item.is_live) || info.entries.find(Boolean);
      if (!info) throw new Error("Arama sonucu bulunamadı.");
      const mediaUrl = info.webpage_url || info.original_url || (info.id && info.extractor_key === "Youtube" ? "https://www.youtube.com/watch?v=" + info.id : "");
      if (!mediaUrl) throw new Error("Sonuç bağlantısı alınamadı.");
      const audioFormat = Array.isArray(info.formats)
        ? info.formats.filter(item => item.vcodec === "none" && item.ext).sort((a, b) => (Number(b.abr) || 0) - (Number(a.abr) || 0))[0]
        : null;
      const id = Math.random().toString(36).slice(2) + Date.now().toString(36);
      songStore.set(id, { url: mediaUrl, title: String(info.title || mediaUrl), ext: audioFormat?.ext || info.ext || "webm", formatId: audioFormat?.format_id || null });
      if (songStore.size > 120) songStore.delete(songStore.keys().next().value);
      return json(res, 200, { id, title: info.title || mediaUrl, duration: info.duration || null });
    } catch (error) {
      return json(res, 400, { error: String(error?.message || error).slice(0, 900) });
    }
  }

  if (url.pathname.startsWith("/stream/")) {
    const id = decodeURIComponent(url.pathname.slice("/stream/".length));
    const song = songStore.get(id);
    if (!song) {
      res.writeHead(404, { "Access-Control-Allow-Origin": STEAM_ORIGIN, "Vary": "Origin" });
      return res.end("Song not found");
    }
    const contentTypes = {
      webm: "audio/webm", m4a: "audio/mp4", mp4: "audio/mp4",
      mp3: "audio/mpeg", ogg: "audio/ogg", opus: "audio/ogg", wav: "audio/wav"
    };
    res.writeHead(200, {
      "Content-Type": contentTypes[song.ext] || "application/octet-stream",
      "Access-Control-Allow-Origin": STEAM_ORIGIN,
      "Vary": "Origin",
      "Access-Control-Allow-Private-Network": "true",
      "Cache-Control": "no-store",
      "Accept-Ranges": "none"
    });
    const child = spawn(ytdlp, [
      ...commonYtDlpArgs(), "-q", "--no-progress", "-f", song.formatId || "bestaudio/best",
      "-o", "-", "--", song.url
    ], { stdio: ["ignore", "pipe", "pipe"], windowsHide: true });
    let errorText = "";
    child.stderr.setEncoding("utf8");
    child.stderr.on("data", chunk => {
      errorText += chunk;
      if (errorText.length > 4000) errorText = errorText.slice(-4000);
    });
    child.stdout.pipe(res);
    child.on("error", error => {
      console.error("yt-dlp stream error:", error.message);
      if (!res.headersSent) res.writeHead(502);
      res.end();
    });
    child.on("close", code => {
      if (code !== 0) console.error("yt-dlp stream ended with code " + code + ": " + errorText.trim().slice(-700));
      if (!res.writableEnded) res.end();
    });
    res.on("close", () => {
      if (!res.writableEnded) child.kill();
    });
    return;
  }

  return json(res, 404, { error: "Not found" });
}

const server = createServer((req, res) => {
  Promise.resolve(handleRequest(req, res)).catch(error => {
    console.error("Local audio server error:", error);
    if (!res.headersSent) json(res, 500, { error: "Internal error" });
    else res.end();
  });
});
server.listen(0, "127.0.0.1");
await once(server, "listening");
const serverPort = server.address().port;
const baseUrl = "http://127.0.0.1:" + serverPort;

async function unusedPort() {
  const temp = createNetServer();
  temp.listen(0, "127.0.0.1");
  await once(temp, "listening");
  const port = temp.address().port;
  await new Promise(resolve => temp.close(resolve));
  return port;
}

class CdpClient {
  constructor(url) {
    this.url = url;
    this.nextId = 0;
    this.pending = new Map();
    this.ws = null;
  }
  async connect() {
    this.ws = new WebSocket(this.url);
    await new Promise((resolve, reject) => {
      this.ws.addEventListener("open", resolve, { once: true });
      this.ws.addEventListener("error", reject, { once: true });
    });
    this.ws.addEventListener("message", event => {
      let message;
      try { message = JSON.parse(String(event.data)); } catch { return; }
      if (!message.id) return;
      const item = this.pending.get(message.id);
      if (!item) return;
      this.pending.delete(message.id);
      if (message.error) item.reject(new Error(message.error.message || "CDP error"));
      else item.resolve(message.result || {});
    });
    this.ws.addEventListener("close", () => {
      for (const item of this.pending.values()) item.reject(new Error("Chrome connection closed."));
      this.pending.clear();
    });
    return this;
  }
  send(method, params = {}) {
    const id = ++this.nextId;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }
  async evaluate(expression) {
    const result = await this.send("Runtime.evaluate", {
      expression, awaitPromise: true, returnByValue: true, userGesture: true
    });
    if (result.exceptionDetails) {
      throw new Error(result.exceptionDetails.exception?.description || result.exceptionDetails.text || "Page script failed.");
    }
    return result.result?.value;
  }
  close() {
    try { this.ws?.close(); } catch {}
  }
}

function installSteamPage(config) {
  const app = window.g_FriendsUIApp;
  if (!app || !app.ChatStore || !app.FriendStore) throw new Error("Steam Friends UI is not ready.");
  if (window.__mercanSteamMusic?.installed) return "already-installed";

  const me = app.FriendStore.m_self;
  const accountId = String(me.accountid || me.accountID || "");
  const botName = String(me.persona_name || me.m_strPersonaName || me.name || "MercanBot");
  if (!accountId) throw new Error("Steam account ID could not be read.");

  const entries = Array.from(app.ChatStore.m_mapChatGroups.entries());
  const match = entries.find(([, group]) => String(group.name || "").toLowerCase() === config.groupName.toLowerCase());
  if (!match) {
    const names = entries.map(([, group]) => group.name).filter(Boolean).slice(0, 20).join(", ");
    throw new Error("Steam grubu bulunamadı: " + config.groupName + ". Hesabı gruba ekle; görülen gruplar: " + names);
  }
  const groupId = match[0];
  const group = match[1];
  const groupRooms = Array.from(group.m_mapRooms.values());
  if (!groupRooms.length) throw new Error("Steam grubunda henüz sohbet kanalı görünmüyor.");

  const audioContext = new AudioContext({ latencyHint: "interactive" });
  const gain = audioContext.createGain();
  gain.gain.value = config.volume;
  let microphone = null;

  app.VoiceStore.SetUseEchoCancellation(false);
  app.VoiceStore.SetUseAutoGainControl(false);
  app.VoiceStore.SetUseNoiseCancellation(false);
  app.VoiceStore.SetUseNoiseGateLevel(0);

  const mediaDevices = navigator.mediaDevices;
  if (!mediaDevices) throw new Error("Browser mediaDevices API is unavailable.");
  const originalGetUserMedia = mediaDevices.getUserMedia.bind(mediaDevices);
  mediaDevices.getUserMedia = async constraints => {
    if (constraints && constraints.audio) {
      await audioContext.resume();
      if (microphone) gain.disconnect(microphone);
      microphone = audioContext.createMediaStreamDestination();
      gain.connect(microphone);
      return microphone.stream;
    }
    return originalGetUserMedia(constraints);
  };
  navigator.getUserMedia = (constraints, success, failure) => {
    mediaDevices.getUserMedia(constraints).then(success, failure);
  };

  const audio = new Audio();
  audio.crossOrigin = "anonymous";
  audio.preload = "auto";
  const mediaSource = audioContext.createMediaElementSource(audio);
  mediaSource.connect(gain);

  let current = null;
  let queue = [];
  let repeat = false;
  let lastRoom = null;
  let playing = false;

  function send(room, text) {
    try {
      if (room && typeof room.SendChatMessage === "function") {
        const safeText = String(text)
          .replace(/@everyone/gi, "@ everyone")
          .replace(/@here/gi, "@ here")
          .replace(/\[\/?mention(?:=\d+)?\]/gi, "");
        room.SendChatMessage(safeText.slice(0, 3500));
      }
    } catch (error) {
      console.warn("Steam chat reply failed:", error);
    }
  }

  async function playSong(song, room) {
    current = song;
    lastRoom = room || lastRoom;
    playing = true;
    await audioContext.resume();
    audio.src = config.baseUrl + "/stream/" + encodeURIComponent(song.id);
    audio.load();
    try {
      await audio.play();
      send(lastRoom, "🎶 Şimdi çalıyor: " + song.title);
    } catch (error) {
      playing = false;
      current = null;
      send(lastRoom, "❌ Ses başlatılamadı: " + String(error.message || error).slice(0, 250));
      await playNext(lastRoom);
    }
  }

  async function playNext(room) {
    if (current || queue.length === 0) {
      if (!current && queue.length === 0) playing = false;
      return;
    }
    await playSong(queue.shift(), room);
  }

  audio.addEventListener("ended", async () => {
    if (repeat && current) {
      const song = current;
      current = null;
      await playSong(song, lastRoom);
    } else {
      current = null;
      playing = false;
      await playNext(lastRoom);
    }
  });
  audio.addEventListener("error", async () => {
    if (!current) return;
    const failed = current;
    current = null;
    playing = false;
    send(lastRoom, "❌ Çalma hatası: " + failed.title);
    await playNext(lastRoom);
  });

  async function handleCommand(room, text) {
    lastRoom = room;
    const line = String(text || "").trim();
    const split = line.indexOf(" ");
    const command = (split < 0 ? line : line.slice(0, split)).toLowerCase();
    const argument = split < 0 ? "" : line.slice(split + 1).trim();

    if (command === "help" || command === "commands") {
      send(room, "🎵 Steam komutları: play <şarkı/link>, skip, pause, resume, queue, volume [0-100], loop, stop, leave, join.");
      return;
    }
    if (command === "join") {
      try {
        const activeGroupId = Array.from(app.ChatStore.m_mapChatGroups.entries())
          .find(([, item]) => String(item.name || "").toLowerCase() === config.groupName.toLowerCase())?.[0] ?? null;
        if (!activeGroupId) throw new Error("Steam grubu bulunamadı.");
        app.ChatStore.IncRefActiveChatRoomGroup(activeGroupId, true);
        await app.ChatStore.SendActiveChatRoomGroupsToServer();
        app.GroupMemberStore.RegisterForGroupMemberList(() => {}, activeGroupId);
        app.GroupMemberStore.PerformInitialPopulate(activeGroupId);
        const voiceGroup = app.ChatStore.GetChatRoomGroup(activeGroupId);
        const channel = voiceGroup.voiceRoomList.find(item => item.name === config.voiceName);
        if (!channel) throw new Error("Ses kanalı bulunamadı: " + config.voiceName);
        channel.StartVoiceChat();
        window.currentVoiceChat = channel;
        send(room, "🔊 " + config.voiceName + " kanalına katıldım.");
      } catch (error) {
        send(room, "❌ Ses kanalına katılamadım: " + String(error.message || error).slice(0, 250));
      }
      return;
    }
    if (command === "play" || command === "p" || command === "playurl") {
      const activeVoiceId = app.VoiceStore.GetActiveVoiceChatID();
      if (activeVoiceId == null || activeVoiceId === 0 || activeVoiceId === "0") {
        send(room, "Önce ses kanalına katılmam gerekiyor. `join` komutunu kullan.");
        return;
      }
      if (!argument) {
        if (current && audio.paused) {
          await audio.play();
          send(room, "▶️ Devam ediyor: " + current.title);
        } else if (current) {
          send(room, "Şu anda zaten çalıyor: " + current.title);
        } else {
          send(room, "Bir şarkı adı veya bağlantı yaz: play <şarkı>");
        }
        return;
      }
      if (queue.length >= 100) {
        send(room, "❌ Kuyruk dolu (en fazla 100 şarkı).");
        return;
      }
      try {
        const response = await fetch(config.baseUrl + "/resolve?q=" + encodeURIComponent(argument));
        const item = await response.json();
        if (!response.ok) throw new Error(item.error || "Şarkı bulunamadı.");
        queue.push(item);
        send(room, "➕ Kuyruğa eklendi: " + item.title);
        await playNext(room);
      } catch (error) {
        send(room, "❌ Bulunamadı: " + String(error.message || error).slice(0, 500));
      }
      return;
    }
    if (command === "skip" || command === "next") {
      if (!current && queue.length === 0) return send(room, "Atlanacak şarkı yok.");
      audio.pause();
      audio.removeAttribute("src");
      current = null;
      playing = false;
      await playNext(room);
      send(room, "⏭️ Şarkı atlandı.");
      return;
    }
    if (command === "pause") {
      if (!current) return send(room, "Çalan bir şarkı yok.");
      audio.pause();
      playing = false;
      send(room, "⏸️ Duraklatıldı.");
      return;
    }
    if (command === "resume") {
      if (!current) return send(room, "Devam ettirilecek şarkı yok.");
      await audio.play();
      playing = true;
      send(room, "▶️ Devam ediyor.");
      return;
    }
    if (command === "queue" || command === "q") {
      const rows = [];
      if (current) rows.push("🎶 Şimdi: " + current.title);
      queue.slice(0, 10).forEach((song, index) => rows.push((index + 1) + ". " + song.title));
      if (queue.length > 10) rows.push("… ve " + (queue.length - 10) + " şarkı daha");
      send(room, rows.length ? rows.join("\n") : "Kuyruk boş.");
      return;
    }
    if (command === "volume" || command === "vol") {
      if (!argument) return send(room, "🔊 Ses: " + Math.round(gain.gain.value * 100) + "%");
      const level = Number(argument);
      if (!Number.isInteger(level) || level < 0 || level > 100) return send(room, "Ses seviyesi 0-100 arasında olmalı.");
      gain.gain.value = level / 100;
      send(room, "🔊 Ses: " + level + "%");
      return;
    }
    if (command === "loop" || command === "repeat") {
      repeat = !repeat;
      send(room, repeat ? "🔁 Tekrar açık." : "Tekrar kapalı.");
      return;
    }
    if (command === "stop") {
      queue = [];
      current = null;
      playing = false;
      audio.pause();
      audio.removeAttribute("src");
      send(room, "⏹️ Durduruldu, kuyruk temizlendi.");
      return;
    }
    if (command === "leave") {
      queue = [];
      current = null;
      playing = false;
      audio.pause();
      audio.removeAttribute("src");
      app.VoiceStore.EndVoiceChatInternal();
      send(room, "👋 Steam ses kanalından ayrıldım.");
      return;
    }
    send(room, "Komut bulunamadı. Komutları görmek için help yaz.");
  }

  function patchRoomNotifications() {
    const rooms = Array.from(group.m_mapRooms.values());
    for (const room of rooms) {
      const proto = Object.getPrototypeOf(room);
      if (!proto || typeof proto.CheckShouldNotify !== "function" || proto.__mercanMusicPatched) continue;
      const original = proto.CheckShouldNotify;
      Object.defineProperty(proto, "__mercanMusicPatched", { value: true, configurable: true });
      proto.CheckShouldNotify = function (message, text, rawText) {
        try {
          const belongsToGroup = Array.from(group.m_mapRooms.values()).some(item => item === this);
          const raw = String(rawText || "");
          const tag = "[mention=" + accountId + "]";
          if (belongsToGroup && raw.includes(tag)) {
            let commandText = String(text || "").trim();
            const nameIndex = commandText.toLowerCase().indexOf(botName.toLowerCase());
            if (nameIndex >= 0) commandText = commandText.slice(nameIndex + botName.length);
            commandText = commandText.replace(/^[\s,:@-]+/, "").trim();
            if (commandText) handleCommand(this, commandText).catch(error => {
              console.error("Steam command failed:", error);
              send(this, "❌ Komut çalıştırılamadı: " + String(error.message || error).slice(0, 250));
            });
          }
        } catch (error) {
          console.error("Steam message hook failed:", error);
        }
        return original.apply(this, arguments);
      };
    }
  }

  window.__mercanSteamMusic = {
    installed: true, accountId, botName, groupName: config.groupName,
    voiceName: config.voiceName, queue, get current() { return current; },
    get playing() { return playing; }, patchRoomNotifications
  };

  patchRoomNotifications();
  setInterval(patchRoomNotifications, 1500);

  return "ready:" + botName + ":" + accountId;
}

async function freePort() {
  const server = createNetServer();
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const port = server.address().port;
  await new Promise(resolve => server.close(resolve));
  return port;
}

async function waitForPage(port) {
  const deadline = Date.now() + 60000;
  while (Date.now() < deadline) {
    try {
      const response = await fetch("http://127.0.0.1:" + port + "/json/list");
      const targets = await response.json();
      const page = targets.find(item => item.type === "page" && item.webSocketDebuggerUrl && item.url.includes("steamcommunity.com/chat"));
      if (page) return page;
    } catch {}
    await delay(500);
  }
  throw new Error("Chrome's Steam Chat tab did not appear.");
}

async function main() {
  const chromePath = findChrome();
  if (!chromePath) {
    throw new Error("Steam özelliği için Google Chrome veya Chromium gerekli. STEAM_CHROME ile çalıştırılabilir dosyanın yolunu belirtebilirsin.");
  }
  mkdirSync(profileDir, { recursive: true, mode: 0o700 });
  const debugPort = await freePort();
  const chromeArgs = [
    "--user-data-dir=" + profileDir,
    "--no-first-run",
    "--no-default-browser-check",
    "--autoplay-policy=no-user-gesture-required",
    "--use-fake-ui-for-media-stream",
    "--remote-debugging-address=127.0.0.1",
    "--remote-debugging-port=" + debugPort,
    "--remote-allow-origins=*",
    "--disable-background-timer-throttling",
    "--disable-renderer-backgrounding",
    "https://steamcommunity.com/chat"
  ];
  if (process.env.STEAM_HEADLESS === "1") chromeArgs.unshift("--headless=new");
  const chrome = spawn(chromePath, chromeArgs, { stdio: "ignore", windowsHide: false });
  chrome.on("error", error => console.error("Chrome başlatılamadı:", error.message));

  let stopping = false;
  const cleanup = () => {
    if (stopping) return;
    stopping = true;
    try { chrome.kill(); } catch {}
    try { server.close(); } catch {}
  };
  process.once("SIGINT", cleanup);
  process.once("SIGTERM", cleanup);
  process.once("exit", cleanup);

  console.log("Steam Chat Chromium açıldı: ilk girişte bot hesabıyla oturum aç ve Steam Guard adımını tamamla.");
  console.log("Kullanılan hesap: ayrı bir Steam bot hesabı önerilir.");
  console.log("Chrome profili Steam oturumunu içerir; bu klasörü paylaşma: " + profileDir);
  console.log("Hedef grup: " + groupName + " | Ses kanalı: " + voiceName);

  let connected = false;
  while (!stopping && chrome.exitCode === null) {
    let cdp;
    try {
      const page = await waitForPage(debugPort);
      cdp = await new CdpClient(page.webSocketDebuggerUrl).connect();
      await cdp.send("Runtime.enable");
      await cdp.send("Page.enable");
      await cdp.send("Page.setBypassCSP", { enabled: true });

      let loggedIn = false;
      while (!stopping && chrome.exitCode === null && !loggedIn) {
        try {
          loggedIn = Boolean(await cdp.evaluate("Boolean(window.g_FriendsUIApp && window.g_FriendsUIApp.FriendStore && window.g_FriendsUIApp.ChatStore)"));
        } catch {
          break;
        }
        if (!loggedIn) {
          if (!connected) console.log("Steam girişini bekliyorum. Açılan Chrome penceresinde oturum aç.");
          await delay(2000);
        }
      }
      if (!loggedIn) {
        cdp.close();
        await delay(1500);
        continue;
      }

      const config = { baseUrl, groupName, voiceName: voiceName, volume };
      const expression = "(" + installSteamPage.toString() + ")(" + JSON.stringify(config) + ")";
      const installed = await cdp.evaluate(expression);
      if (installed === "already-installed") {
        console.log("Steam botu zaten kurulu.");
      } else {
        console.log("Steam sohbet komutları hazır: @" + (await cdp.evaluate("window.__mercanSteamMusic.botName")) + " help");
      }

      if (!connected) {
        const groupId = await cdp.evaluate("Array.from(g_FriendsUIApp.ChatStore.m_mapChatGroups.entries()).find(([,g]) => String(g.name || '').toLowerCase() === " + JSON.stringify(groupName.toLowerCase()) + ")?.[0] ?? null");
        const joinResult = await cdp.evaluate("(async () => {"
          + "const groupId = " + JSON.stringify(groupId) + ";"
          + "g_FriendsUIApp.ChatStore.IncRefActiveChatRoomGroup(groupId, true);"
          + "await g_FriendsUIApp.ChatStore.SendActiveChatRoomGroupsToServer();"
          + "g_FriendsUIApp.GroupMemberStore.RegisterForGroupMemberList(() => {}, groupId);"
          + "g_FriendsUIApp.GroupMemberStore.PerformInitialPopulate(groupId);"
          + "const group = g_FriendsUIApp.ChatStore.GetChatRoomGroup(groupId);"
          + "const channel = group.voiceRoomList.find(item => item.name === " + JSON.stringify(voiceName) + ");"
          + "if (!channel) throw new Error('Steam ses kanalı bulunamadı: ' + " + JSON.stringify(voiceName) + ");"
          + "channel.StartVoiceChat(); window.currentVoiceChat = channel; return channel.name;"
          + "})()");
        console.log("Steam ses kanalına katıldı: " + joinResult);
        connected = true;
      }

      while (!stopping && chrome.exitCode === null) {
        await delay(5000);
        const healthy = await cdp.evaluate("Boolean(window.g_FriendsUIApp && window.__mercanSteamMusic && window.__mercanSteamMusic.installed)");
        if (!healthy) { connected = false; break; }
      }
      cdp.close();
    } catch (error) {
      connected = false;
      if (!stopping) console.error("Steam bridge:", error.message || error);
      cdp?.close();
      await delay(3000);
    }
  }
  cleanup();
}

main().catch(error => {
  console.error("Steam Music Bot başlatılamadı:", error.message || error);
  try { server.close(); } catch {}
  process.exitCode = 1;
});
