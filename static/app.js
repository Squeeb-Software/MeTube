"use strict";

/* ===================================================================== *
 *  MeTube front end — hash-routed single page app, no dependencies.
 * ===================================================================== */

const $ = (sel, el = document) => el.querySelector(sel);
window.thumbLoaded = img => { if (img.naturalHeight > img.naturalWidth * 0.8) img.classList.add("portrait"); };
const $$ = (sel, el = document) => [...el.querySelectorAll(sel)];
const view = $("#view");

const S = {
  videos: [], active: [], byId: new Map(),
  channels: [], chanByKey: new Map(),
  playlists: [], plByKey: new Map(),
  folders: new Map(), rootKey: "",
  progress: {}, roots: [], status: {}, loaded: false,
  folderMeta: {}, userPlaylistsRaw: [], userPlaylists: [],
};

const LS = {
  get(k, d) { try { const v = localStorage.getItem("ts:" + k); return v === null ? d : JSON.parse(v); } catch { return d; } },
  set(k, v) { try { localStorage.setItem("ts:" + k, JSON.stringify(v)); } catch {} },
};

/* ---------------------------- formatting ---------------------------- */

const esc = s => String(s ?? "").replace(/[&<>"']/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const plural = (n, w, many) => `${n.toLocaleString()} ${n === 1 ? w : many || w + "s"}`;

function fmtDur(sec) {
  if (sec == null || !isFinite(sec)) return "";
  sec = Math.max(0, Math.floor(sec));
  const h = Math.floor(sec / 3600), m = Math.floor(sec % 3600 / 60), s = sec % 60;
  return (h ? h + ":" + String(m).padStart(2, "0") : m) + ":" + String(s).padStart(2, "0");
}
function fmtLong(sec) {
  if (!sec) return "0m";
  const h = Math.floor(sec / 3600), m = Math.round(sec % 3600 / 60);
  return h ? `${h}h ${m}m` : `${m}m`;
}
function fmtCount(n) {
  if (n == null) return "";
  for (const [d, s] of [[1e9, "B"], [1e6, "M"], [1e3, "K"]]) if (n >= d) return (n / d).toFixed(n < d * 10 ? 1 : 0).replace(/\.0$/, "") + s;
  return String(n);
}
function parseYMD(d) {
  if (!d || !/^\d{8}$/.test(d)) return null;
  return new Date(+d.slice(0, 4), +d.slice(4, 6) - 1, +d.slice(6, 8));
}
function ago(date) {
  if (!date) return "";
  const s = (Date.now() - date.getTime()) / 1000;
  for (const [u, n] of [["year", 31536000], ["month", 2592000], ["week", 604800], ["day", 86400], ["hour", 3600], ["minute", 60]])
    if (s >= n) { const v = Math.floor(s / n); return `${v} ${u}${v > 1 ? "s" : ""} ago`; }
  return "just now";
}
const fmtDate = d => d ? d.toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" }) : "";
const fmtSize = b => b >= 1099511627776 ? (b / 1099511627776).toFixed(2) + " TB" : b >= 1073741824 ? (b / 1073741824).toFixed(2) + " GB" : (b / 1048576).toFixed(1) + " MB";

function hue(str) { let h = 0; for (const c of str) h = (h * 31 + c.charCodeAt(0)) >>> 0; return h % 360; }
function avatar(name, key, size = "") {
  const letter = (name.match(/[\p{L}\p{N}]/u) || ["?"])[0];
  const h = hue(key || name);
  return `<span class="avatar ${size}" style="background:linear-gradient(135deg,hsl(${h} 55% 42%),hsl(${(h + 40) % 360} 60% 30%))">${esc(letter)}</span>`;
}

const ICON = {
  check: `<svg viewBox="0 0 24 24"><path d="m5 12.5 4.5 4.5L19 7.5"/></svg>`,
  eye: `<svg viewBox="0 0 24 24"><path d="M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12z"/><circle cx="12" cy="12" r="3"/></svg>`,
  undo: `<svg viewBox="0 0 24 24"><path d="M9 14 4 9l5-5"/><path d="M4 9h10a6 6 0 0 1 0 12h-3"/></svg>`,
  theater: `<svg viewBox="0 0 24 24"><rect x="2.5" y="6" width="19" height="12" rx="2"/></svg>`,
  folder: `<svg viewBox="0 0 24 24"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/></svg>`,
  folderPlus: `<svg viewBox="0 0 24 24"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zM12 10v6M9 13h6"/></svg>`,
  move: `<svg viewBox="0 0 24 24"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zM10 13h6M13.5 10.5 16 13l-2.5 2.5"/></svg>`,
  next: `<svg viewBox="0 0 24 24"><path d="M5 5v14l10-7zM19 5v14"/></svg>`,
  film: `<svg viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="16" rx="2"/><path d="M7 4v16M17 4v16M3 9h4M3 15h4M17 9h4M17 15h4"/></svg>`,
  select: `<svg viewBox="0 0 24 24"><rect x="4" y="4" width="16" height="16" rx="3"/><path d="m8.5 12 2.5 2.5 4.5-5"/></svg>`,
  broom: `<svg viewBox="0 0 24 24"><path d="M14 4 9.5 11M6 12h8l2 8H4z"/></svg>`,
  list: `<svg viewBox="0 0 24 24"><path d="M4 6h12M4 11h12M4 16h7M16 14v7l5-3.5z"/></svg>`,
  listAdd: `<svg viewBox="0 0 24 24"><path d="M4 6h12M4 11h12M4 16h8M18 13v8M14 17h8"/></svg>`,
  drive: `<svg viewBox="0 0 24 24"><rect x="3" y="13" width="18" height="7" rx="2"/><path d="M5 13 7.5 5h9L19 13M7 16.5h.01"/></svg>`,
  up: `<svg viewBox="0 0 24 24"><path d="M12 19V5M6 11l6-6 6 6"/></svg>`,
  pencil: `<svg viewBox="0 0 24 24"><path d="M4 20h4L19 9l-4-4L4 16zM13.5 6.5l4 4"/></svg>`,
  trash: `<svg viewBox="0 0 24 24"><path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3"/></svg>`,
  grip: `<svg viewBox="0 0 24 24"><path d="M9 6h.01M15 6h.01M9 12h.01M15 12h.01M9 18h.01M15 18h.01" stroke-width="3"/></svg>`,
  x: `<svg viewBox="0 0 24 24"><path d="M6 6l12 12M18 6 6 18"/></svg>`,
  sparkle: `<svg viewBox="0 0 24 24"><path d="M12 3v4M12 17v4M3 12h4M17 12h4M6 6l2.5 2.5M15.5 15.5 18 18M6 18l2.5-2.5M15.5 8.5 18 6"/></svg>`,
};

/* ------------------------------- data ------------------------------- */

async function api(path, opts) {
  const r = await fetch(path, opts);
  if (!r.ok) {
    let msg = `${r.status}`, hint = "";
    try { const j = await r.json(); msg = j.error || msg; hint = j.hint || ""; } catch {}
    const err = new Error(msg);
    err.hint = hint;
    throw err;
  }
  return r.json();
}
const post = (path, body = {}) => api(path, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });

function folderLabel(key) {
  if (key === S.rootKey) return "Library";
  const f = S.folders.get(key);
  return f ? f.display : prettyFolder(key.split("/").pop() || "Library");
}

function pathLabel(key) {
  const out = [];
  for (let c = S.folders.get(key); c && c.key !== S.rootKey; c = S.folders.get(c.parent)) out.unshift(c.display);
  return out.join(" / ") || folderLabel(key);
}

/* "truth_nukes" -> "Truth nukes", "channel_dl" -> "Channel downloads", "old_youtube-dl" -> "Old youtube-dl".
   Names that already have capitals are left alone. Your own names (Rename) always win. */
function prettyFolder(raw) {
  if (/[A-Z]/.test(raw)) return raw;
  const words = raw.split(/[_\s]+/).filter(Boolean).map(w =>
    /^(youtube-dl|yt-dlp)$/.test(w) ? w : w === "dl" ? "downloads" : w.replace(/-dl$/, " downloads").replace(/-/g, " "));
  const out = words.join(" ");
  return out ? out[0].toUpperCase() + out.slice(1) : raw;
}

function applyFolderMeta() {
  for (const f of S.folders.values()) {
    const m = S.folderMeta[f.key] || {};
    f.display = f.key === S.rootKey ? "Library" : f.library ? f.name : (m.name || prettyFolder(f.name));
    f.desc = m.desc || f.infoDesc || "";
  }
  for (const f of S.folders.values()) f.children.sort((a, b) => a.display.localeCompare(b.display, undefined, { sensitivity: "base", numeric: true }));
}

async function loadLibrary() {
  const data = await api("/api/library");
  S.progress = data.progress || {};
  S.libs = data.roots;   // [{id, name, path, exists, videos, size}]
  setStatus(data);

  // Folders
  S.folders = new Map(data.folders.map(f => [f.key, { ...f, infoDesc: f.desc, children: [], videos: [], total: 0, size: 0, cover: null, coverAdded: 0 }]));
  // One library: its folder is the root. Several: a virtual "Library" root holds them all.
  const libRoots = data.folders.filter(f => f.parent == null);
  S.multi = libRoots.length > 1;
  if (S.multi) {
    S.rootKey = "";
    S.folders.set("", { key: "", name: "Library", parent: null, virtual: true, children: [], videos: [], total: 0, size: 0, cover: null, coverAdded: 0 });
    for (const r of libRoots) S.folders.get(r.key).parent = "";
  } else {
    S.rootKey = libRoots[0]?.key ?? "";
  }
  for (const f of S.folders.values()) if (f.parent != null && S.folders.has(f.parent)) S.folders.get(f.parent).children.push(f);
  for (const l of S.libs) if (S.folders.has(l.id)) S.folders.get(l.id).path = l.path;
  S.folderMeta = data.folder_meta || {};
  S.userPlaylistsRaw = data.user_playlists || [];
  applyFolderMeta();

  S.videos = data.videos;
  S.byId = new Map(S.videos.map(v => [v.id, v]));
  const chans = new Map(), pls = new Map();
  for (const v of S.videos) {
    v._date = parseYMD(v.upload_date);
    v._search = [v.title, v.channel, v.playlist, v.filename, v.folder].join(" ").toLowerCase();
    // Folder totals (each ancestor counts the video)
    let f = S.folders.get(v.folder);
    if (f) f.videos.push(v);
    while (f) {
      f.total++; f.size += v.size;
      if (v.added > f.coverAdded) { f.cover = v.id; f.coverAdded = v.added; }
      f = f.parent != null ? S.folders.get(f.parent) : null;
    }
    if (v.archived) continue;
    if (v.channel_key) {
      let c = chans.get(v.channel_key);
      if (!c) chans.set(v.channel_key, c = { key: v.channel_key, name: v.channel, followers: v.channel_followers, videos: [], latest: 0 });
      c.videos.push(v);
      c.latest = Math.max(c.latest, v.added);
    }
    if (v.playlist) {
      const pk = "p_" + hue(v.playlist + "|" + (v.channel_key || v.folder)).toString(36) + v.playlist.length;
      let p = pls.get(pk);
      if (!p) pls.set(pk, p = { key: pk, name: v.playlist, channel: v.channel, folder: v.folder, videos: [] });
      p.videos.push(v);
    }
  }
  S.active = S.videos.filter(v => !v.archived);
  S.channels = [...chans.values()].sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" }));
  S.chanByKey = chans;
  for (const p of pls.values()) p.videos.sort((a, b) => (a.playlist_index ?? 1e9) - (b.playlist_index ?? 1e9) || a.title.localeCompare(b.title, undefined, { numeric: true }));
  S.playlists = [...pls.values()].sort((a, b) => a.name.localeCompare(b.name));
  S.plByKey = pls;
  buildUserPlaylists();
  S.loaded = true;
  renderSidebarFolders();
  const missing = S.libs.filter(l => !l.exists);
  $("#libinfo").innerHTML = `${plural(S.videos.length, "video")} · ${plural(S.libs.length, "library", "libraries")}` +
    (missing.length ? `<br><a href="#/libraries" class="warn">${plural(missing.length, "library", "libraries")} not found</a>` : "");
}

function renderSidebarFolders() {
  const link = f => `<a href="#/folder/${encodeURIComponent(f.key)}" data-folder="${esc(f.key)}" title="${esc(f.desc || f.display)}">${ICON.folder}<span>${esc(f.display)}</span><small>${f.total}</small></a>`;
  const tops = r => r.children.filter(f => f.total > 0 || f.children.length);
  const root = S.folders.get(S.rootKey);
  $("#sideLibLabel").hidden = S.multi;
  $("#sideFolders").innerHTML = !root ? "" : !S.multi ? tops(root).map(link).join("")
    : root.children.map(r => `<a class="side-lib" href="#/folder/${encodeURIComponent(r.key)}" data-folder="${esc(r.key)}" title="${esc(S.folders.get(r.key).path || "")}">${ICON.drive}<span>${esc(r.display)}</span><small>${r.total}</small></a>
        ${tops(r).map(link).join("")}`).join("");
  renderSidebarPlaylists();
}

function renderSidebarPlaylists() {
  $("#sidePlLabel").hidden = !S.userPlaylists.length;
  $("#sidePlaylists").innerHTML = S.userPlaylists.map(p =>
    `<a href="#/playlist/${p.key}" data-pl="${p.key}" title="${esc(p.name)}">${ICON.list}<span>${esc(p.name)}</span><small>${p.videos.length}</small></a>`).join("");
}

/* Your playlists: lists of video ids kept in data/playlists.json. Videos stay where they are on disk. */
function buildUserPlaylists() {
  for (const k of [...S.plByKey.keys()]) if (k.startsWith("u_")) S.plByKey.delete(k);
  S.userPlaylists = S.userPlaylistsRaw.map(r => {
    const videos = r.items.map(id => S.byId.get(id)).filter(Boolean);
    const p = { key: "u_" + r.id, id: r.id, user: true, name: r.name, description: r.description || "", items: r.items,
                videos, missing: r.items.length - videos.length, updated: r.updated };
    S.plByKey.set(p.key, p);
    return p;
  }).sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base", numeric: true }));
}

async function playlistCall(path, body) {
  const r = await post(path, body);
  const i = S.userPlaylistsRaw.findIndex(p => p.id === r.id);
  if (path.endsWith("/delete")) S.userPlaylistsRaw.splice(i, 1);
  else if (i >= 0) S.userPlaylistsRaw[i] = r;
  else S.userPlaylistsRaw.push(r);
  buildUserPlaylists();
  renderSidebarPlaylists();
  return r;
}

const prog = id => S.progress[id] || null;
const isWatched = id => !!(S.progress[id] && S.progress[id].watched);
function pct(v) {
  const p = prog(v.id);
  if (!p || p.watched || !p.position) return 0;
  const d = p.duration || v.duration;
  return d ? Math.min(100, (p.position / d) * 100) : 0;
}
const inProgress = v => !isWatched(v.id) && pct(v) > 1 && pct(v) < 95;

async function saveProgress(id, body, beacon = false) {
  const p = S.progress[id] = Object.assign(S.progress[id] || { position: 0, watched: false }, body, { updated: Date.now() / 1000 });
  if (body.watched) p.position = 0;
  const json = JSON.stringify(body);
  if (beacon && navigator.sendBeacon) {
    navigator.sendBeacon(`/api/progress/${encodeURIComponent(id)}`, new Blob([json], { type: "application/json" }));
    return;
  }
  try { await fetch(`/api/progress/${encodeURIComponent(id)}`, { method: "POST", headers: { "Content-Type": "application/json" }, body: json }); } catch {}
}

/* --------------------------- status polling -------------------------- */

let pollTimer = null;
function setStatus(st) {
  const was = S.status;
  S.status = st;
  const pill = $("#statusPill");
  const f = st.fetch || {};
  if (st.scanning) { pill.hidden = false; pill.innerHTML = `<i class="dot"></i>${esc(st.scan_progress || "Scanning library…")}`; }
  else if (f.running) { pill.hidden = false; pill.innerHTML = `<i class="dot"></i>Fetching info ${f.done}/${f.total}`; }
  else pill.hidden = true;
  const badge = $("#tidyBadge");
  badge.textContent = st.tidy_count || "";
  badge.hidden = !st.tidy_count;
  window.updateDlBadge?.(st);
  const busy = st.scanning || f.running || st.downloads?.active;
  if (busy && !pollTimer) pollTimer = setInterval(pollStatus, 2000);
  if (!busy && pollTimer) { clearInterval(pollTimer); pollTimer = null; }
  return was;
}
async function pollStatus() {
  let st;
  try { st = await api("/api/status"); } catch { return; }
  const was = setStatus(st);
  const finishedScan = was.scanning && !st.scanning;
  const fetchTick = st.fetch?.running && was.fetch && st.last_scan !== was.last_scan;
  const finishedFetch = was.fetch?.running && !st.fetch?.running;
  const finishedDownload = (was.downloads?.active || 0) > (st.downloads?.active || 0);
  if (finishedDownload && st.scanning) return;   // the scan that follows a download will trigger the reload
  if (finishedScan || fetchTick || finishedFetch || finishedDownload) {
    await loadLibrary();
    if (!location.hash.startsWith("#/watch/") && !Sel.on && !$("dialog[open]")) route({ keepScroll: true });
  } else if (location.hash.startsWith("#/tidy")) updateFetchBox();
}

/* ------------------------------ sorting ----------------------------- */

const SORTS = {
  added: { label: "Date added", fn: (a, b) => b.added - a.added },
  published: { label: "Upload date", fn: (a, b) => (b.upload_date || "").localeCompare(a.upload_date || "") || b.added - a.added },
  oldest: { label: "Oldest first", fn: (a, b) => (a.upload_date || "99999999").localeCompare(b.upload_date || "99999999") || a.title.localeCompare(b.title, undefined, { numeric: true }) },
  title: { label: "Title A–Z", fn: (a, b) => a.title.localeCompare(b.title, undefined, { numeric: true, sensitivity: "base" }) },
  longest: { label: "Longest", fn: (a, b) => (b.duration || 0) - (a.duration || 0) },
  shortest: { label: "Shortest", fn: (a, b) => (a.duration || 1e9) - (b.duration || 1e9) },
  biggest: { label: "Largest file", fn: (a, b) => b.size - a.size },
  views: { label: "Most viewed", fn: (a, b) => (b.view_count || 0) - (a.view_count || 0) },
};
const FILTERS = {
  all: { label: "All", fn: () => true },
  unwatched: { label: "Unwatched", fn: v => !isWatched(v.id) },
  progress: { label: "In progress", fn: inProgress },
  watched: { label: "Watched", fn: v => isWatched(v.id) },
};

/* ------------------------------ cards ------------------------------- */

function card(v, { showChannel = true, listQS = "", showFolder = true } = {}) {
  const w = isWatched(v.id), p = pct(v);
  const href = `#/watch/${encodeURIComponent(v.id)}${listQS}`;
  const meta = [v.view_count != null ? fmtCount(v.view_count) + " views" : "", ago(v._date), !v._date && !v.view_count && v.resolution ? v.resolution : ""].filter(Boolean).join(" · ");
  const who = showChannel && v.channel
    ? `<a href="#/channel/${v.channel_key}">${esc(v.channel)}</a>`
    : showFolder ? `<a href="#/folder/${encodeURIComponent(v.folder)}" class="folder-link">${ICON.folder}${esc(folderLabel(v.folder))}</a>` : "";
  return `<div class="card${w ? " is-watched" : ""}${Sel.ids.has(v.id) ? " selected" : ""}" data-id="${esc(v.id)}">
    <a href="${href}" class="thumb">
      <img onload="thumbLoaded(this)" src="/thumb/${encodeURIComponent(v.id)}" alt="" loading="lazy" decoding="async">
      ${v.duration ? `<span class="badge">${fmtDur(v.duration)}</span>` : ""}
      ${p ? `<span class="bar"><i style="width:${p.toFixed(1)}%"></i></span>` : ""}
      ${w ? `<span class="watched-mark">${ICON.check}Watched</span>` : ""}
      ${v.playable === false ? `<span class="warn-mark" title="This file's codecs may not play in a browser">may not play</span>` : ""}
      <span class="sel-box">${ICON.check}</span>
    </a>
    <button class="card-save" data-save-pl="${esc(v.id)}" title="Save to playlist" aria-label="Save to playlist">${ICON.listAdd}</button>
    <button class="card-toggle" data-toggle-watched="${esc(v.id)}" title="${w ? "Mark as unwatched" : "Mark as watched"}" aria-label="${w ? "Mark as unwatched" : "Mark as watched"}">${w ? ICON.undo : ICON.check}</button>
    <div class="card-body">
      ${showChannel && v.channel ? `<a href="#/channel/${v.channel_key}" title="${esc(v.channel)}">${avatar(v.channel, v.channel_key)}</a>` : ""}
      <div style="min-width:0">
        <a href="${href}" class="card-title" title="${esc(v.title)}">${esc(v.title)}</a>
        ${who ? `<div class="card-meta">${who}</div>` : ""}
        <div class="card-meta">${esc(meta) || "&nbsp;"}</div>
      </div>
    </div>
  </div>`;
}

function chanCard(c) {
  return `<a class="chan-card" href="#/channel/${c.key}">${avatar(c.name, c.key, "md")}<b>${esc(c.name)}</b><span>${plural(c.videos.length, "video")}</span></a>`;
}

function folderCard(f) {
  const subs = f.children.length;
  return `<a class="folder-card" href="#/folder/${encodeURIComponent(f.key)}">
    <div class="thumb">${f.cover ? `<img onload="thumbLoaded(this)" src="/thumb/${encodeURIComponent(f.cover)}" alt="" loading="lazy">` : `<span class="folder-empty">${ICON.folder}</span>`}
      <span class="folder-count">${f.total}<small>videos</small></span></div>
    <div class="folder-body"><b title="${esc(f.display)}">${ICON.folder}${esc(f.display)}</b>
      <span>${f.desc ? esc(f.desc) : subs ? plural(subs, "subfolder") : fmtSize(f.size)}</span></div>
  </a>`;
}

function plCard(p) {
  const first = p.videos[0];
  const sub = p.user ? (p.description || "Your playlist") : (p.channel || folderLabel(p.folder));
  return `<a class="card pl-card${p.user ? " user-pl" : ""}" href="#/playlist/${p.key}">
    <div class="thumb">${first ? `<img onload="thumbLoaded(this)" src="/thumb/${encodeURIComponent(first.id)}" alt="" loading="lazy">` : `<span class="folder-empty">${ICON.list}</span>`}
      <span class="pl-count">${p.videos.length}<small>videos</small></span></div>
    <div class="card-body"><div style="min-width:0"><div class="card-title">${esc(p.name)}</div><div class="card-meta">${esc(sub)}</div></div></div>
  </a>`;
}

/* A grid that renders in pages as you scroll, so big libraries stay snappy. */
function pagedGrid(container, items, render, page = 60) {
  let shown = 0;
  container.innerHTML = "";
  const sentinel = document.createElement("div");
  sentinel.className = "sentinel";
  const io = new IntersectionObserver(es => { if (es.some(e => e.isIntersecting)) more(); }, { rootMargin: "800px" });
  function more() {
    const chunk = items.slice(shown, shown + page);
    container.insertAdjacentHTML("beforeend", chunk.map(render).join(""));
    shown += chunk.length;
    if (shown >= items.length) io.disconnect();
  }
  more();
  container.after(sentinel);
  if (shown < items.length) io.observe(sentinel);
  gridCleanup.push(() => { io.disconnect(); sentinel.remove(); });
}
let gridCleanup = [];

function videoListPage({ title, sub = "", items, key, showChannel = true, showFolder = true, defaultSort = "added", head = "", extraToolbar = "", listQS = "", fixedOrder = false }) {
  const sort = LS.get("sort:" + key, defaultSort), filter = LS.get("filter:" + key, "all");
  view.insertAdjacentHTML("beforeend", `${head || `<h1 class="page-title">${esc(title)}</h1>${sub ? `<p class="page-sub">${sub}</p>` : ""}`}
    <div class="toolbar">
      <div class="seg" id="filters">${Object.entries(FILTERS).map(([k, f]) => `<button data-f="${k}" class="${k === filter ? "on" : ""}">${f.label}</button>`).join("")}</div>
      <select id="sort" aria-label="Sort">${fixedOrder ? `<option value="">Playlist order</option>` : ""}${Object.entries(SORTS).map(([k, s]) => `<option value="${k}"${k === sort && !fixedOrder ? " selected" : ""}>${s.label}</option>`).join("")}</select>
      ${extraToolbar}
      <button class="btn" id="selectBtn" title="Select videos to move or mark">${ICON.select}Select</button>
      <span class="count" id="count"></span>
    </div>
    <div class="grid" id="grid"></div>`);
  const draw = () => {
    const s = $("#sort").value, f = $("#filters .on").dataset.f;
    if (s) LS.set("sort:" + key, s);
    LS.set("filter:" + key, f);
    const list = items().filter(FILTERS[f].fn);
    if (s) list.sort(SORTS[s].fn);
    Sel.visible = list;
    $("#count").textContent = plural(list.length, "video");
    gridCleanup.forEach(fn => fn()); gridCleanup = [];
    if (!list.length) { $("#grid").innerHTML = `<p class="page-sub">Nothing here.</p>`; return; }
    pagedGrid($("#grid"), list, v => card(v, { showChannel, showFolder, listQS }));
  };
  $("#sort").onchange = draw;
  $("#filters").onclick = e => {
    const b = e.target.closest("button"); if (!b) return;
    $("#filters .on").classList.remove("on"); b.classList.add("on"); draw();
  };
  $("#selectBtn").onclick = () => Sel.on ? Sel.exit() : Sel.enter();
  draw();
  return draw;
}

/* ---------------------------- selection ----------------------------- */

const Sel = {
  on: false, ids: new Set(), visible: [],
  enter() {
    this.on = true; this.ids.clear();
    document.body.classList.add("selecting");
    $("#selectBtn")?.classList.add("on");
    this.renderBar();
  },
  exit() {
    this.on = false; this.ids.clear();
    document.body.classList.remove("selecting");
    $("#selectBtn")?.classList.remove("on");
    $$(".card.selected").forEach(c => c.classList.remove("selected"));
    $("#selbar").hidden = true;
  },
  toggle(id, el) {
    this.ids.has(id) ? this.ids.delete(id) : this.ids.add(id);
    el?.classList.toggle("selected", this.ids.has(id));
    this.renderBar();
  },
  renderBar() {
    const bar = $("#selbar"), n = this.ids.size;
    bar.hidden = false;
    bar.innerHTML = `<b>${n} selected</b>
      <button class="btn" data-a="all">${n && n === this.visible.length ? "Select none" : "Select all " + this.visible.length}</button>
      <button class="btn primary" data-a="move" ${n ? "" : "disabled"}>${ICON.move}Move to…</button>
      <button class="btn" data-a="playlist" ${n ? "" : "disabled"}>${ICON.listAdd}Add to playlist</button>
      <button class="btn" data-a="watched" ${n ? "" : "disabled"}>${ICON.check}Watched</button>
      <button class="btn" data-a="unwatched" ${n ? "" : "disabled"}>${ICON.undo}Unwatched</button>
      <button class="btn ghost-x" data-a="done">Done</button>`;
  },
};

$("#selbar").addEventListener("click", async e => {
  const a = e.target.closest("[data-a]")?.dataset.a;
  if (!a) return;
  if (a === "done") return Sel.exit();
  if (a === "all") {
    const all = Sel.ids.size === Sel.visible.length && Sel.ids.size > 0;
    Sel.ids = all ? new Set() : new Set(Sel.visible.map(v => v.id));
    $$(".card[data-id]").forEach(c => c.classList.toggle("selected", Sel.ids.has(c.dataset.id)));
    return Sel.renderBar();
  }
  const ids = [...Sel.ids];
  if (a === "move") return openMoveDialog(ids);
  if (a === "playlist") return openPlaylistDialog(ids);
  if (a === "watched" || a === "unwatched") {
    await Promise.all(ids.map(id => saveProgress(id, a === "watched" ? { watched: true } : { watched: false, position: 0 })));
    toast(`Marked ${plural(ids.length, "video")} as ${a}`);
    Sel.exit();
    route({ keepScroll: true });
  }
});

// In selection mode a click on a card selects it instead of opening it.
document.addEventListener("click", e => {
  if (!Sel.on) return;
  const c = e.target.closest(".card[data-id]");
  if (!c || e.target.closest(".card-toggle")) return;
  e.preventDefault(); e.stopPropagation();
  Sel.toggle(c.dataset.id, c);
}, true);

/* ---------------------------- move dialog ---------------------------- */

function openMoveDialog(ids, onDone) {
  const dlg = $("#moveDlg");
  const fromFolders = new Set(ids.map(id => S.byId.get(id)?.folder));
  let chosen = fromFolders.size === 1 ? [...fromFolders][0] : (S.multi ? S.folders.get("").children[0]?.key : S.rootKey);
  const all = [...S.folders.values()].filter(f => !f.virtual).sort((a, b) => a.key.localeCompare(b.key, undefined, { sensitivity: "base", numeric: true }));
  dlg.innerHTML = `<form method="dialog" class="dlg">
    <h2>Move ${ids.length === 1 ? `“${esc(S.byId.get(ids[0])?.title)}”` : plural(ids.length, "video")}</h2>
    <p class="muted">The video files and anything next to them with the same name (subtitles, .info.json, thumbnails) are moved together. Nothing is overwritten.</p>
    <input type="search" id="fsearch" placeholder="Filter folders…" autocomplete="off">
    <div class="ftree" id="ftree"></div>
    <div class="newfolder"><input id="newName" placeholder="New folder name" autocomplete="off"><button type="button" class="btn" id="mkBtn">${ICON.folderPlus}<span id="mkLabel"></span></button></div>
    <div class="dlg-actions"><button class="btn" value="cancel">Cancel</button><button type="button" class="btn primary" id="moveGo"></button></div>
  </form>`;
  const depth = k => k.split("/").length - 1;
  const draw = () => {
    const q = $("#fsearch", dlg).value.trim().toLowerCase();
    $("#ftree", dlg).innerHTML = all.filter(f => !q || (f.key + " " + f.display).toLowerCase().includes(q)).map(f =>
      `<button type="button" class="frow${f.key === chosen ? " on" : ""}" data-k="${esc(f.key)}" style="padding-left:${10 + (q ? 0 : depth(f.key) * 18)}px">
        ${f.library ? ICON.drive : ICON.folder}<span>${esc(f.library ? (S.multi ? f.display + " (top level)" : "Library (top level)") : q ? pathLabel(f.key) : f.display)}</span><small>${f.total || ""}</small></button>`).join("") || `<p class="muted" style="padding:10px">No folders match.</p>`;
    $("#moveGo", dlg).textContent = `Move to “${folderLabel(chosen)}”`;
    $("#moveGo", dlg).disabled = ids.every(id => S.byId.get(id)?.folder === chosen);
    $("#mkLabel", dlg).textContent = `Create in “${folderLabel(chosen)}”`;
  };
  $("#fsearch", dlg).oninput = draw;
  $("#ftree", dlg).onclick = e => { const r = e.target.closest(".frow"); if (r) { chosen = r.dataset.k; draw(); } };
  $("#ftree", dlg).ondblclick = e => { if (e.target.closest(".frow")) $("#moveGo", dlg).click(); };
  $("#mkBtn", dlg).onclick = async () => {
    const name = $("#newName", dlg).value.trim();
    if (!name) return $("#newName", dlg).focus();
    try {
      const { key } = await post("/api/mkdir", { parent: chosen, name });
      const f = { key, name, display: prettyFolder(name), parent: chosen, children: [], videos: [], total: 0, size: 0 };
      S.folders.set(key, f); S.folders.get(chosen)?.children.push(f); all.push(f);
      all.sort((a, b) => a.key.localeCompare(b.key, undefined, { sensitivity: "base", numeric: true }));
      chosen = key; $("#newName", dlg).value = ""; draw();
      $(`.frow[data-k="${CSS.escape(key)}"]`, dlg)?.scrollIntoView({ block: "nearest" });
    } catch (err) { toast(err.message); }
  };
  $("#newName", dlg).onkeydown = e => { if (e.key === "Enter") { e.preventDefault(); $("#mkBtn", dlg).click(); } };
  $("#moveGo", dlg).onclick = async () => {
    const btn = $("#moveGo", dlg);
    btn.disabled = true; btn.textContent = "Moving…";
    try {
      const r = await post("/api/move", { ids, folder: chosen });
      dlg.close();
      toast(r.errors.length ? `Moved ${r.moved}. ${r.errors[0]}${r.errors.length > 1 ? ` (+${r.errors.length - 1} more)` : ""}` : `Moved ${plural(r.moved, "video")} to “${folderLabel(chosen)}”`);
      if (Sel.on) Sel.exit();
      await loadLibrary();
      onDone ? onDone() : route({ keepScroll: true });
    } catch (err) { toast("Move failed: " + err.message); draw(); }
  };
  draw();
  dlg.showModal();
  $(".frow.on", dlg)?.scrollIntoView({ block: "center" });
}

/* ------------------------------ pages ------------------------------- */

function emptyLibrary() {
  if (S.status.scanning) {
    view.innerHTML = `<div class="empty">${ICON.film}<h2>Scanning your library…</h2><p>${esc(S.status.scan_progress || "Reading folders")}. The first scan of a big drive reads every file once; after that it's quick.</p></div>`;
    return;
  }
  view.innerHTML = `<div class="empty">${ICON.film}
    <h2>Your library is empty</h2>
    <p>${S.libs.length ? `Library folders: ${S.libs.map(l => `<code>${esc(l.path)}</code>${l.exists ? "" : " <span class=\"warn\">(not found)</span>"}`).join(", ")}.<br>` : ""}
    Add the folder(s) your YouTube downloads live in, or download into one with yt-dlp and press <b>Rescan</b>.</p>
    <p><a class="btn primary" href="#/libraries">${ICON.drive}Manage libraries</a></p></div>`;
}

const sec = (t, link, body, cls = "row") => `<section class="section"><div class="section-head"><h2>${t}</h2>${link ? `<a href="${link}">See all →</a>` : ""}</div><div class="${cls}">${body}</div></section>`;

const Pages = {
  home() {
    if (!S.videos.length) return emptyLibrary();
    const A = S.active;
    const cont = A.filter(inProgress).sort((a, b) => (prog(b.id).updated || 0) - (prog(a.id).updated || 0)).slice(0, 20);
    const recent = [...A].sort(SORTS.added.fn).slice(0, 24);
    const pick = A.filter(v => !isWatched(v.id) && !inProgress(v)).sort(() => Math.random() - .5).slice(0, 12);
    const root = S.folders.get(S.rootKey);
    const libRoots = !root ? [] : S.multi ? root.children : [root];
    const tops = libRoots.flatMap(r => r.children).filter(f => f.total && f.name.toLowerCase() !== "archived");
    const loose = libRoots.flatMap(r => r.videos);
    view.innerHTML =
      (cont.length ? sec("Continue watching", "", cont.map(v => card(v)).join("")) : "") +
      (S.userPlaylists.length ? sec("Your playlists", "#/playlists", S.userPlaylists.map(plCard).join("")) : "") +
      sec("Folders", "#/folders", tops.map(folderCard).join(""), "row folder-row") +
      sec("Recently added", "#/videos", recent.map(v => card(v)).join("")) +
      (S.channels.length ? sec("Channels", "#/channels", [...S.channels].sort((a, b) => b.latest - a.latest).slice(0, 24).map(chanCard).join(""), "row chan-row") : "") +
      (S.playlists.length ? sec("Playlists", "#/playlists", S.playlists.slice(0, 12).map(plCard).join("")) : "") +
      (pick.length ? sec("Something you haven't watched", "", pick.map(v => card(v)).join("")) : "") +
      (loose.length ? sec(`Not in any folder <small class="hint">${plural(loose.length, "video")} sitting at the top level</small>`, S.multi ? "" : `#/folder/${encodeURIComponent(S.rootKey)}`, loose.map(v => card(v, { showFolder: false })).join("")) : "");
  },

  videos() {
    if (!S.videos.length) return emptyLibrary();
    view.innerHTML = "";
    videoListPage({ title: "All videos", sub: `${plural(S.active.length, "video")} · ${fmtLong(S.active.reduce((n, v) => n + (v.duration || 0), 0))} · ${fmtSize(S.active.reduce((n, v) => n + v.size, 0))}`, items: () => S.active, key: "all" });
  },

  folders() { Pages.folder(S.rootKey); },

  folder(key) {
    const f = S.folders.get(key);
    if (!f) return notFound();
    const crumbs = [];
    for (let c = f; c; c = c.parent != null ? S.folders.get(c.parent) : null) crumbs.unshift(c);
    const isRoot = key === S.rootKey;
    const includeSubs = LS.get("subfolders", false);
    const dur = f.videos.reduce((n, v) => n + (v.duration || 0), 0);
    view.innerHTML = `<nav class="crumbs">${crumbs.map((c, i) => i === crumbs.length - 1 ? `<span>${esc(c.display)}</span>` : `<a href="#/folder/${encodeURIComponent(c.key)}">${esc(c.display)}</a>`).join(`<i>/</i>`)}</nav>
      <h1 class="page-title">${f.library && S.multi ? ICON.drive : ICON.folder} ${esc(isRoot ? (S.multi ? "Libraries" : "Folders") : f.display)}${!isRoot && f.display !== f.name ? `<small class="disk-name" title="Name on disk">${esc(f.name)}</small>` : ""}</h1>
      <p class="page-sub">${f.library && f.path ? `<code class="lib-path">${esc(f.path)}</code><br>` : ""}${f.desc ? `<span class="fdesc">${esc(f.desc)}</span><br>` : ""}${plural(f.total, "video")}${f.children.length ? ` in ${f.virtual ? plural(f.children.length, "library", "libraries") : plural(f.children.length, "subfolder")}` : ""} · ${fmtSize(f.size)}</p>
      ${f.children.length ? `<div class="folder-grid">${f.children.map(folderCard).join("")}</div>` : ""}
      <div class="folder-actions">${f.virtual ? `<a class="btn" href="#/libraries">${ICON.drive}Manage libraries</a>`
        : f.library ? `<a class="btn" href="#/libraries">${ICON.drive}Library settings</a>` : `<button class="btn" id="renameBtn">${ICON.pencil}Rename / describe</button>`}
        ${f.virtual ? "" : `<button class="btn" id="newSub">${ICON.folderPlus}New folder here</button>`}</div>`;
    $("#renameBtn") && ($("#renameBtn").onclick = () => editFolder(f));
    $("#newSub") && ($("#newSub").onclick = async () => {
      const name = prompt(`New folder inside “${f.display}”:`);
      if (!name) return;
      try { await post("/api/mkdir", { parent: key, name }); await post("/api/rescan"); toast(`Created “${name}”`); setTimeout(async () => { await loadLibrary(); route({ keepScroll: true }); }, 400); }
      catch (err) { toast(err.message); }
    });
    if (!f.videos.length && !(includeSubs && f.total)) {
      if (!f.children.length) view.insertAdjacentHTML("beforeend", `<p class="page-sub">This folder is empty.</p>`);
      else if (f.total) view.insertAdjacentHTML("beforeend", `<label class="switch sub-toggle"><input type="checkbox" id="subToggle">Show videos from all subfolders</label>`);
      $("#subToggle")?.addEventListener("change", e => { LS.set("subfolders", e.target.checked); route({ keepScroll: true }); });
      return;
    }
    const collect = (fo, out = []) => { out.push(...fo.videos); fo.children.forEach(c => collect(c, out)); return out; };
    videoListPage({
      head: `<h2 class="sub-h">${includeSubs ? "All videos in here" : isRoot ? "Loose videos" : "Videos"} <small class="hint">${fmtLong(dur)}</small></h2>`,
      items: () => includeSubs ? collect(f) : f.videos,
      key: "folder", defaultSort: "title", showFolder: includeSubs,
      extraToolbar: f.children.length ? `<label class="switch"><input type="checkbox" id="subToggle"${includeSubs ? " checked" : ""}>Include subfolders</label>` : "",
    });
    $("#subToggle")?.addEventListener("change", e => { LS.set("subfolders", e.target.checked); route({ keepScroll: true }); });
  },

  channels() {
    if (!S.channels.length) {
      view.innerHTML = `<div class="empty">${ICON.sparkle}<h2>No channels yet</h2><p>Channels come from each video's info. Videos in <code>channel_dl/&lt;Name&gt;</code> are grouped automatically; for everything else, use <a href="#/tidy" class="link">Tidy up → Fetch video info</a>.</p></div>`;
      return;
    }
    view.innerHTML = `<h1 class="page-title">Channels</h1><p class="page-sub">${plural(S.channels.length, "channel")}</p><div class="chan-grid">${S.channels.map(chanCard).join("")}</div>`;
  },

  channel(key) {
    const c = S.chanByKey.get(key);
    if (!c) return notFound();
    const total = c.videos.reduce((n, v) => n + (v.duration || 0), 0);
    const watched = c.videos.filter(v => isWatched(v.id)).length;
    view.innerHTML = "";
    videoListPage({
      head: `<div class="chan-head">${avatar(c.name, c.key, "lg")}<div><h1>${esc(c.name)}</h1>
        <p>${plural(c.videos.length, "video")} · ${fmtLong(total)} · ${watched} watched${c.followers ? ` · ${fmtCount(c.followers)} subscribers` : ""}</p></div></div>`,
      items: () => c.videos, key: "chan", showChannel: false, defaultSort: "published",
    });
  },

  playlists() {
    view.innerHTML = `<h1 class="page-title">Playlists</h1>
      <div class="section-head" style="margin-top:18px"><h2>Your playlists</h2><button class="btn" id="newPl">${ICON.listAdd}New playlist</button></div>
      ${S.userPlaylists.length ? `<div class="grid">${S.userPlaylists.map(plCard).join("")}</div>`
        : `<p class="page-sub">Make playlists from any videos, wherever they're filed — nothing gets moved. Use <b>Save</b> on a video, the ${ICON.listAdd.replace("<svg", '<svg class="inline-ico"')} button on a thumbnail, or <b>Select → Add to playlist</b>.</p>`}
      <div class="section-head" style="margin-top:34px"><h2>From your downloads</h2><span class="hint">folders in playlist_dl/ and playlist info</span></div>
      ${S.playlists.length ? `<div class="grid">${S.playlists.map(plCard).join("")}</div>` : `<p class="page-sub">None yet.</p>`}`;
    $("#newPl").onclick = async () => {
      const v = await formDialog({ title: "New playlist", fields: [{ name: "name", label: "Name" }, { name: "description", label: "Description (optional)", multiline: true }], submit: "Create" });
      if (!v) return;
      try { const r = await playlistCall("/api/playlists", v); location.hash = "#/playlist/u_" + r.id; } catch (err) { toast(err.message); }
    };
  },

  playlist(key) {
    const p = S.plByKey.get(key);
    if (!p) return notFound();
    if (p.user) return userPlaylistPage(p);
    const first = p.videos.find(v => !isWatched(v.id)) || p.videos[0];
    view.innerHTML = "";
    videoListPage({
      head: `<h1 class="page-title">${esc(p.name)}</h1>
        <p class="page-sub">${esc(p.channel || folderLabel(p.folder))} · ${plural(p.videos.length, "video")} · ${fmtLong(p.videos.reduce((n, v) => n + (v.duration || 0), 0))}</p>
        <div class="toolbar"><a class="btn primary" href="#/watch/${encodeURIComponent(first.id)}?list=${p.key}">▶&nbsp; ${first === p.videos[0] ? "Play" : "Continue"}</a></div>`,
      items: () => [...p.videos], key: "pl", fixedOrder: true, listQS: `?list=${p.key}`, showFolder: false,
    });
  },

  search(q) {
    const terms = q.toLowerCase().split(/\s+/).filter(Boolean);
    const items = terms.length ? S.videos.filter(v => terms.every(t => v._search.includes(t))) : [];
    const chans = terms.length ? S.channels.filter(c => terms.every(t => c.name.toLowerCase().includes(t))) : [];
    const folders = terms.length ? [...S.folders.values()].filter(f => f.key !== S.rootKey && terms.every(t => (f.name + " " + f.display + " " + (f.desc || "")).toLowerCase().includes(t))) : [];
    const upl = terms.length ? S.userPlaylists.filter(p => terms.every(t => (p.name + " " + p.description).toLowerCase().includes(t))) : [];
    view.innerHTML = `<h1 class="page-title">Results for “${esc(q)}”</h1>
      ${folders.length ? `<section class="section"><div class="row folder-row">${folders.map(folderCard).join("")}</div></section>` : ""}
      ${upl.length ? `<section class="section"><div class="row">${upl.map(plCard).join("")}</div></section>` : ""}
      ${chans.length ? `<section class="section"><div class="row chan-row">${chans.map(chanCard).join("")}</div></section>` : ""}`;
    videoListPage({ head: " ", items: () => items, key: "search", defaultSort: "title" });
  },

  async tidy() {
    view.innerHTML = `<div class="page-sub">Checking…</div>`;
    const t = await api("/api/tidy");
    if (!location.hash.startsWith("#/tidy")) return;
    const leftSize = t.leftovers.reduce((n, x) => n + x.size, 0);
    const dupFiles = t.duplicates.reduce((n, g) => n + g.items.length - 1, 0);
    const where = k => `<a href="#/folder/${encodeURIComponent(k)}" class="folder-link" title="${esc(k)}">${ICON.folder}${esc(k === S.rootKey ? "top level" : pathLabel(k))}</a>`;
    view.innerHTML = `<h1 class="page-title">Tidy up</h1>
      <p class="page-sub">Nothing here deletes files. “Archive” moves things into an <code>archived/</code> folder in your library, keeping their original sub-folders, so you can review them and delete or restore them yourself.</p>

      <section class="tidy-card" id="fetchBox"></section>

      <section class="tidy-card">
        <h2>${ICON.broom} Unfinished downloads <span class="pill-n">${t.leftovers.length}</span></h2>
        ${t.leftovers.length ? `<p class="muted">Partial <code>.part</code> files, unmerged <code>.f###</code> streams and sync temp files — ${fmtSize(leftSize)} in total. If you want these videos, re-run the download; yt-dlp will finish or redo them.</p>
          <div class="tlist">${t.leftovers.map(x => `<div class="trow"><span class="tname" title="${esc(x.name)}">${esc(x.name)}</span>${where(x.folder)}<span class="tsize">${fmtSize(x.size)}</span></div>`).join("")}</div>
          <button class="btn primary" id="archLeft">Archive all ${t.leftovers.length}</button>` : `<p class="muted">None — nice.</p>`}
      </section>

      <section class="tidy-card">
        <h2>${ICON.film} Possible duplicates <span class="pill-n">${t.duplicates.length}</span></h2>
        ${t.duplicates.length ? `<p class="muted">Same video ID, or the same title and length. The best copy (has an ID, highest resolution, largest) is kept unticked; ticked copies get archived.</p>
          <div id="dups">${t.duplicates.map((g, gi) => `<div class="dup">
            <div class="dup-h"><b>${esc(g.title)}</b><small>${esc(g.reason)}</small></div>
            ${g.items.map(x => `<label class="trow"><input type="checkbox" data-token="${x.token}"${x.keep ? "" : " checked"}>
              <a class="tname" href="#/watch/${encodeURIComponent(x.id)}" title="${esc(x.name)}">${esc(x.name)}</a>${where(x.folder)}
              <span class="tsize">${[x.resolution, fmtDur(x.duration), fmtSize(x.size)].filter(Boolean).join(" · ")}</span>${x.keep ? `<span class="keep">keep</span>` : ""}</label>`).join("")}
          </div>`).join("")}</div>
          <button class="btn primary" id="archDup">Archive ticked copies (${dupFiles})</button>` : `<p class="muted">No duplicates found.</p>`}
      </section>

      ${t.unplayable.length ? `<section class="tidy-card"><h2>${ICON.eye} May not play in a browser <span class="pill-n">${t.unplayable.length}</span></h2>
        <p class="muted">These use codecs browsers often can't decode. Remux/convert them with ffmpeg, or play them in mpv/VLC.</p>
        <div class="tlist">${t.unplayable.map(x => `<div class="trow"><a class="tname" href="#/watch/${encodeURIComponent(x.id)}">${esc(x.title)}</a>${where(x.folder)}<span class="tsize">${esc(x.codecs)}</span></div>`).join("")}</div></section>` : ""}

      ${t.empty_folders.length ? `<section class="tidy-card"><h2>${ICON.folder} Empty folders <span class="pill-n">${t.empty_folders.length}</span></h2>
        <div class="tlist">${t.empty_folders.map(k => `<div class="trow">${where(k)}</div>`).join("")}</div></section>` : ""}`;

    S.tidy = t;
    updateFetchBox();
    $("#archLeft") && ($("#archLeft").onclick = () => archive(t.leftovers.map(x => x.token), "unfinished download file"));
    $("#archDup") && ($("#archDup").onclick = () => archive($$("#dups input:checked").map(i => i.dataset.token), "duplicate video"));
    $("#dups")?.addEventListener("change", () => { $("#archDup").textContent = `Archive ticked copies (${$$("#dups input:checked").length})`; });
  },
};

function updateFetchBox() {
  const box = $("#fetchBox");
  if (!box || !S.tidy) return;
  const t = S.tidy, f = S.status.fetch || {};
  const running = f.running;
  const pctDone = f.total ? Math.round(f.done / f.total * 100) : 0;
  box.innerHTML = `<h2>${ICON.sparkle} Video info <span class="pill-n">${t.meta_missing}</span></h2>
    <p class="muted">${t.meta_missing ? `<b>${plural(t.meta_missing, "video")}</b> have a YouTube ID in the filename but no info file, so there's no channel, upload date, description, chapters or proper thumbnail.
      MeTube can look them up <b>once</b> with yt-dlp (needs internet; about a second per video). The info is saved in MeTube's own <code>data/</code> folder — nothing is written to your video folders — and after that everything works offline.`
      : `Every video with a YouTube ID has its info.`}
      ${t.meta_failed ? `<br>${plural(t.meta_failed, "video")} couldn't be looked up (deleted, private or blocked on YouTube).` : ""}
      ${t.no_id ? `<br>${plural(t.no_id, "file")} have no ID in the filename, so they can't be looked up.` : ""}</p>
    ${running ? `<div class="progress"><i style="width:${pctDone}%"></i></div><p class="muted">${f.done} / ${f.total} checked · ${f.ok} found · ${f.failed} unavailable</p>` : ""}
    ${f.error ? `<p class="warn">${esc(f.error)}</p>` : ""}
    ${!S.status.have_ytdlp ? `<p class="warn">yt-dlp isn't installed or isn't on PATH.</p>` : ""}
    <div class="row-btns">
      ${running ? `<button class="btn" id="fetchStop">Stop</button>` : t.meta_missing && S.status.have_ytdlp ? `<button class="btn primary" id="fetchGo">${ICON.sparkle}Fetch info for ${plural(t.meta_missing, "video")}</button>` : ""}
      ${!running && t.meta_failed ? `<button class="btn" id="fetchRetry">Retry unavailable ones</button>` : ""}
    </div>`;
  $("#fetchGo") && ($("#fetchGo").onclick = async () => { const r = await post("/api/meta/fetch"); setStatus(r); updateFetchBox(); });
  $("#fetchRetry") && ($("#fetchRetry").onclick = async () => { const r = await post("/api/meta/fetch", { retry_failed: true }); setStatus(r); updateFetchBox(); });
  $("#fetchStop") && ($("#fetchStop").onclick = async () => { await post("/api/meta/stop"); toast("Stopping after the current batch…"); });
}

async function archive(tokens, what) {
  if (!tokens.length) return toast("Nothing selected");
  if (!confirm(`Move ${plural(tokens.length, what)} into the archived/ folder?\n\nNothing is deleted — you can move them back or delete them yourself later.`)) return;
  try {
    const r = await post("/api/tidy/archive", { tokens });
    toast(r.errors.length ? `Archived ${r.moved}. ${r.errors[0]}` : `Archived ${plural(r.moved, "item")}`);
    await loadLibrary();
    Pages.tidy();
  } catch (err) { toast("Failed: " + err.message); }
}

function notFound() {
  view.innerHTML = `<div class="empty">${ICON.film}<h2>Not found</h2><p>That item isn't in your library. It may have been moved or deleted — try Rescan.</p><p><a class="btn" href="#/">Go home</a></p></div>`;
}

function linkify(text) {
  if (!text) return "";
  return esc(text)
    .replace(/https?:\/\/[^\s<>"')\]]+/g, u => `<a href="${u}" target="_blank" rel="noopener noreferrer">${u}</a>`)
    .replace(/(^|[\s(\[])((?:\d{1,2}:)?\d{1,2}:\d{2})(?=$|[\s)\].,:\-–])/gm, (m, pre, ts) =>
      `${pre}<a href="#" data-seek="${ts.split(":").reduce((a, n) => a * 60 + +n, 0)}">${ts}</a>`);
}

/* ------------------------------ watch page --------------------------- */

/* A link can point at something newer than our copy of the library (e.g. a video that
   just finished downloading). Reload, and if the server is still scanning, wait for it. */
async function ensureInLibrary(has) {
  if (has()) return true;
  view.innerHTML = `<div class="page-sub">Loading…</div>`;
  await loadLibrary();
  for (let i = 0; !has() && i < 60; i++) {
    const st = await api("/api/status");
    setStatus(st);
    if (!st.scanning && !st.downloads?.active && i > 1) break;
    view.innerHTML = `<div class="empty">${ICON.film}<h2>Adding it to your library…</h2><p>${esc(st.scan_progress || "Finishing the scan")}</p></div>`;
    await new Promise(r => setTimeout(r, 1000));
    await loadLibrary();
  }
  return has();
}

Pages.watch = async function (id, params) {
  if (!(await ensureInLibrary(() => S.byId.has(id)))) return notFound();
  if (location.hash.split("?")[0] !== `#/watch/${encodeURIComponent(id)}`) return;
  view.innerHTML = `<div class="page-sub">Loading…</div>`;
  let v;
  try { v = await api(`/api/video/${encodeURIComponent(id)}`); } catch { return notFound(); }
  if (location.hash.split("?")[0] !== `#/watch/${encodeURIComponent(id)}`) return;
  v._date = parseYMD(v.upload_date);

  // Up next: the playlist it was opened from, else the channel (unwatched, upload order), else its folder (title order).
  const pl = params.get("list") && S.plByKey.get(params.get("list"));
  const chan = v.channel_key && S.chanByKey.get(v.channel_key);
  let queue, upNext, queueTitle;
  if (pl) {
    queue = pl.videos;
    if (params.get("shuffle")) {
      try {
        const order = JSON.parse(sessionStorage.getItem("ts:shuffle:" + pl.key) || "[]").map(i => S.byId.get(i)).filter(Boolean);
        if (order.length) queue = order;
      } catch {}
    }
    const qi = queue.findIndex(x => x.id === id);
    upNext = queue.slice(qi + 1); queueTitle = (params.get("shuffle") ? "⤮ " : "") + pl.name;
  } else if (chan && chan.videos.length > 1) {
    queue = [...chan.videos].sort(SORTS.oldest.fn); const qi = queue.findIndex(x => x.id === id);
    upNext = queue.slice(qi + 1).concat(queue.slice(0, qi)).filter(x => !isWatched(x.id)); queueTitle = "Up next from " + chan.name;
  } else {
    queue = [...(S.folders.get(v.folder)?.videos || [])].sort(SORTS.title.fn); const qi = queue.findIndex(x => x.id === id);
    upNext = queue.slice(qi + 1).concat(queue.slice(0, qi)); queueTitle = "More in " + folderLabel(v.folder);
  }
  const nextV = upNext[0];
  const listQS = pl ? `?list=${pl.key}${params.get("shuffle") ? "&shuffle=1" : ""}` : "";
  const more = pl ? queue : upNext.slice(0, 40);

  const crumbs = [];
  for (let c = S.folders.get(v.folder); c && c.key !== S.rootKey; c = S.folders.get(c.parent)) crumbs.unshift(c);
  const theater = LS.get("theater", false);
  const w = isWatched(id);

  view.innerHTML = `<div class="watch${theater ? " theater-mode" : ""}" id="watch">
    <div>
      <div class="player-wrap${theater ? " theater" : ""}" id="pwrap">
        <video id="vid" controls autoplay playsinline preload="metadata" poster="/thumb/${encodeURIComponent(id)}">
          <source src="/media/${encodeURIComponent(id)}">
          ${v.subtitles.map((s, i) => `<track kind="subtitles" srclang="${esc(s.lang.split("-")[0])}" label="${esc(s.label)}" src="/subs/${encodeURIComponent(id)}/${encodeURIComponent(s.lang)}"${i === 0 && LS.get("captions", false) ? " default" : ""}>`).join("")}
        </video>
      </div>
      <h1 class="w-title">${esc(v.title)}</h1>
      <div class="w-bar">
        ${v.channel ? `<a class="w-chan" href="#/channel/${v.channel_key}">${avatar(v.channel, v.channel_key)}<span><b>${esc(v.channel)}</b><small>${plural(chan?.videos.length || 1, "video")} in library</small></span></a>` : `<span class="w-chan"></span>`}
        <div class="w-actions">
          <button class="btn${w ? " on" : ""}" id="watchedBtn">${w ? ICON.check + "Watched" : ICON.eye + "Mark watched"}</button>
          <button class="btn" id="saveBtn" title="Save to playlist">${ICON.listAdd}Save</button>
          <button class="btn" id="moveBtn" title="Move to another folder">${ICON.move}Move</button>
          <button class="btn${theater ? " on" : ""}" id="theaterBtn" title="Theater mode (t)">${ICON.theater}Theater</button>
          ${nextV ? `<a class="btn" href="#/watch/${encodeURIComponent(nextV.id)}${listQS}" title="Next (n)">${ICON.next}Next</a>` : ""}
        </div>
      </div>
      <div class="w-folder">${ICON.folder}<a href="#/folder/${encodeURIComponent(S.rootKey)}">Library</a>${crumbs.map(c => `<i>/</i><a href="#/folder/${encodeURIComponent(c.key)}">${esc(c.display)}</a>`).join("")}</div>
      <div class="desc" id="desc">
        <div class="desc-meta">
          ${v.view_count != null ? `<span>${v.view_count.toLocaleString()} views</span>` : ""}
          ${v._date ? `<span>${fmtDate(v._date)}</span>` : ""}
          ${v.like_count != null ? `<span>${fmtCount(v.like_count)} likes</span>` : ""}
        </div>
        <div class="desc-text" id="descText">${linkify(v.description) || `<span style="color:var(--faint)">No description.${v.meta === "file" && v.yt_id ? ` <a href="#/tidy">Fetch video info</a> to get it.` : ""}</span>`}</div>
        <button class="desc-toggle" id="descToggle" hidden>Show more</button>
        ${v.tags.length ? `<div class="tags">${v.tags.slice(0, 30).map(t => `<a class="tag" href="#/search?q=${encodeURIComponent(t)}">#${esc(t)}</a>`).join("")}</div>` : ""}
        <div class="tech">${[v.resolution, v.fps ? Math.round(v.fps) + "fps" : "", v.vcodec && v.vcodec !== "none" ? v.vcodec.split(".")[0] : "", v.acodec && v.acodec !== "none" ? v.acodec.split(".")[0] : "", v.ext.toUpperCase(), fmtSize(v.size)].filter(Boolean).join(" · ")}
          <br>${esc(v.filename)}${v.webpage_url ? ` · <a href="${esc(v.webpage_url)}" target="_blank" rel="noopener noreferrer">original link</a>` : ""}</div>
      </div>
    </div>
    <aside class="side">
      ${v.chapters.length ? `<div class="chapters" id="chapters"><h3>Chapters</h3>${v.chapters.map((c, i) => `<button class="chapter" data-seek="${c.start}" data-ci="${i}"><time>${fmtDur(c.start)}</time><span>${esc(c.title)}</span></button>`).join("")}</div>` : ""}
      <h3><span>${esc(queueTitle)}</span><label class="switch"><input type="checkbox" id="autoplay"${LS.get("autoplay", true) ? " checked" : ""}>Autoplay</label></h3>
      ${more.length ? more.map(x => `<a class="mini${x.id === id ? " current" : ""}" href="#/watch/${encodeURIComponent(x.id)}${listQS}">
          <span class="thumb"><img onload="thumbLoaded(this)" src="/thumb/${encodeURIComponent(x.id)}" alt="" loading="lazy">${x.duration ? `<span class="badge">${fmtDur(x.duration)}</span>` : ""}${pct(x) ? `<span class="bar"><i style="width:${pct(x).toFixed(1)}%"></i></span>` : ""}</span>
          <span style="min-width:0"><span class="card-title">${esc(x.title)}</span><span class="card-meta" style="display:block">${isWatched(x.id) ? "Watched · " : ""}${esc(ago(x._date) || fmtDur(x.duration))}</span></span></a>`).join("")
        : `<p class="page-sub">Nothing else to play here.</p>`}
      <div class="keys"><kbd>k</kbd>/<kbd>space</kbd> play · <kbd>j</kbd><kbd>l</kbd> ±10s · <kbd>←</kbd><kbd>→</kbd> ±5s · <kbd>f</kbd> fullscreen · <kbd>t</kbd> theater · <kbd>m</kbd> mute · <kbd>c</kbd> captions · <kbd>&lt;</kbd><kbd>&gt;</kbd> speed · <kbd>n</kbd> next · <kbd>0</kbd>–<kbd>9</kbd> jump</div>
    </aside>
  </div>`;

  setupPlayer(v, nextV, listQS);
};

function setupPlayer(v, nextV, listQS) {
  const vid = $("#vid"), id = v.id;
  const p = prog(id);
  let lastSaved = 0, markedWatched = isWatched(id);

  vid.addEventListener("loadedmetadata", () => {
    if (p && !p.watched && p.position > 10 && p.position < vid.duration - 15) {
      vid.currentTime = p.position;
      toast(`Resumed at ${fmtDur(p.position)}`, "Start over", () => { vid.currentTime = 0; });
    }
    vid.playbackRate = LS.get("rate", 1);
  }, { once: true });

  vid.addEventListener("error", () => {
    if (!vid.error && vid.networkState !== 3) return;
    showOverlay(`<p class="player-error"><b>This video can't be played in your browser.</b></p>
      <p class="muted">The file is <code>.${esc(v.ext)}</code>${v.vcodec ? ` (${esc(v.vcodec)}${v.acodec ? " / " + esc(v.acodec) : ""})` : ""}. Browsers handle H.264, VP9 and AV1 video with AAC/Opus audio. Open it in mpv or VLC, or remux it with ffmpeg.</p>`);
  }, true);

  const save = (beacon = false) => {
    if (!vid.duration || !isFinite(vid.duration) || markedWatched) return;
    saveProgress(id, { position: vid.currentTime, duration: vid.duration }, beacon);
    lastSaved = Date.now();
  };
  vid.addEventListener("timeupdate", () => {
    if (!markedWatched && vid.duration && vid.currentTime / vid.duration > 0.92) {
      markedWatched = true;
      saveProgress(id, { watched: true, duration: vid.duration });
      setWatchedBtn(true);
    }
    if (Date.now() - lastSaved > 5000) save();
    highlightChapter(vid.currentTime);
  });
  vid.addEventListener("pause", () => save());
  vid.addEventListener("ratechange", () => LS.set("rate", vid.playbackRate));
  vid.addEventListener("ended", () => {
    if (!markedWatched) { markedWatched = true; saveProgress(id, { watched: true }); setWatchedBtn(true); }
    if (nextV && $("#autoplay").checked) countdown(nextV, listQS);
  });
  const onHide = () => save(true);
  window.addEventListener("pagehide", onHide);
  cleanup.push(() => { save(true); window.removeEventListener("pagehide", onHide); vid.pause(); $("source", vid)?.remove(); vid.removeAttribute("src"); vid.load(); });

  $("#autoplay").onchange = e => LS.set("autoplay", e.target.checked);
  $("#watchedBtn").onclick = () => {
    const now = !isWatched(id);
    markedWatched = now;
    saveProgress(id, now ? { watched: true } : { watched: false, position: vid.currentTime });
    setWatchedBtn(now);
  };
  $("#moveBtn").onclick = () => openMoveDialog([id], () => {
    // Stay on the video; just refresh the folder breadcrumb.
    const t = vid.currentTime, paused = vid.paused;
    Pages.watch(id, new URLSearchParams(location.hash.split("?")[1] || "")).then(() => {
      const nv = $("#vid"); if (!nv) return;
      nv.addEventListener("loadedmetadata", () => { nv.currentTime = t; if (paused) nv.pause(); }, { once: true });
    });
    runCleanup();
  });
  $("#theaterBtn").onclick = toggleTheater;
  $("#saveBtn").onclick = () => openPlaylistDialog([id]);

  const dt = $("#descText"), tog = $("#descToggle");
  if (dt.scrollHeight > dt.clientHeight + 4) {
    tog.hidden = false;
    tog.onclick = () => { const o = $("#desc").classList.toggle("open"); tog.textContent = o ? "Show less" : "Show more"; };
  }

  const seekClick = e => {
    const a = e.target.closest("[data-seek]");
    if (!a) return;
    e.preventDefault();
    vid.currentTime = +a.dataset.seek;
    vid.play();
    if (a.closest(".desc")) $("#pwrap").scrollIntoView({ behavior: "smooth", block: "nearest" });
  };
  view.addEventListener("click", seekClick);
  cleanup.push(() => view.removeEventListener("click", seekClick));

  const chapters = v.chapters;
  let curCh = -1;
  function highlightChapter(t) {
    if (!chapters.length) return;
    let i = -1;
    for (let k = 0; k < chapters.length; k++) if (t >= chapters[k].start) i = k;
    if (i === curCh) return;
    curCh = i;
    $$(".chapter.current").forEach(b => b.classList.remove("current"));
    const b = $(`.chapter[data-ci="${i}"]`);
    if (b) { b.classList.add("current"); const box = $("#chapters"); box.scrollTop = b.offsetTop - box.clientHeight / 2; }
  }
  function setWatchedBtn(on) {
    const b = $("#watchedBtn"); if (!b) return;
    b.classList.toggle("on", on);
    b.innerHTML = on ? ICON.check + "Watched" : ICON.eye + "Mark watched";
  }

  const onKey = e => {
    if (e.target.closest("input, textarea, select, dialog") || e.ctrlKey || e.metaKey || e.altKey) return;
    const k = e.key;
    const seek = d => { vid.currentTime = Math.max(0, Math.min(vid.duration || 0, vid.currentTime + d)); };
    if (k === " " || k === "k") { if (e.target === vid && k === " ") return; vid.paused ? vid.play() : vid.pause(); }
    else if (k === "j") seek(-10);
    else if (k === "l") seek(10);
    else if (k === "ArrowLeft") { if (e.target === vid) return; seek(-5); }
    else if (k === "ArrowRight") { if (e.target === vid) return; seek(5); }
    else if (k === "f") document.fullscreenElement ? document.exitFullscreen() : $("#pwrap").requestFullscreen?.();
    else if (k === "t") toggleTheater();
    else if (k === "m") vid.muted = !vid.muted;
    else if (k === "c") {
      const tracks = [...vid.textTracks]; if (!tracks.length) return toast("No captions for this video");
      const on = tracks.findIndex(t => t.mode === "showing");
      tracks.forEach(t => t.mode = "disabled");
      if (on === -1) { tracks[0].mode = "showing"; toast("Captions: " + tracks[0].label); }
      else if (on + 1 < tracks.length) { tracks[on + 1].mode = "showing"; toast("Captions: " + tracks[on + 1].label); }
      else toast("Captions off");
      LS.set("captions", tracks.some(t => t.mode === "showing"));
    }
    else if (k === ">" || k === "<") {
      const rates = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2, 2.5, 3];
      let i = rates.findIndex(r => r >= vid.playbackRate - 0.01);
      i = Math.max(0, Math.min(rates.length - 1, i + (k === ">" ? 1 : -1)));
      vid.playbackRate = rates[i]; toast(`Speed ${rates[i]}×`);
    }
    else if (k === "n" && nextV) location.hash = `#/watch/${encodeURIComponent(nextV.id)}${listQS}`;
    else if (/^[0-9]$/.test(k) && vid.duration) vid.currentTime = vid.duration * (+k / 10);
    else return;
    e.preventDefault();
  };
  document.addEventListener("keydown", onKey);
  cleanup.push(() => document.removeEventListener("keydown", onKey));
}

function toggleTheater() {
  const on = !LS.get("theater", false);
  LS.set("theater", on);
  $("#watch")?.classList.toggle("theater-mode", on);
  $("#pwrap")?.classList.toggle("theater", on);
  $("#theaterBtn")?.classList.toggle("on", on);
}

function showOverlay(html) {
  $("#pwrap .overlay")?.remove();
  $("#pwrap").insertAdjacentHTML("beforeend", `<div class="overlay"><div class="box">${html}</div></div>`);
  return $("#pwrap .overlay");
}

function countdown(nextV, listQS) {
  let n = 6;
  const ov = showOverlay(`<div class="muted">Up next in <span id="cd">${n}</span></div><h3>${esc(nextV.title)}</h3>
    <div class="actions"><button class="btn" id="cdCancel">Cancel</button><a class="btn primary" href="#/watch/${encodeURIComponent(nextV.id)}${listQS}">Play now</a></div>`);
  const timer = setInterval(() => {
    n--; const el = $("#cd"); if (el) el.textContent = n;
    if (n <= 0) { clearInterval(timer); location.hash = `#/watch/${encodeURIComponent(nextV.id)}${listQS}`; }
  }, 1000);
  $("#cdCancel").onclick = () => { clearInterval(timer); ov.remove(); };
  cleanup.push(() => clearInterval(timer));
}

/* ------------------------------ libraries ----------------------------- */

async function librariesPage() {
  const { libraries } = await api("/api/libraries");
  if (!location.hash.startsWith("#/libraries")) return;
  view.innerHTML = `<h1 class="page-title">${ICON.drive} Libraries</h1>
    <p class="page-sub">The folders MeTube shows videos from. Add as many as you like — e.g. your main drive and an archive drive.
      Removing one only makes MeTube forget it; <b>the files aren't touched</b>, and watch progress and playlist entries come back if you add it again.</p>
    <div class="libs">${libraries.map(l => `<div class="lib-card${l.exists ? "" : " missing"}">
      <div class="lib-ico">${ICON.drive}</div>
      <div class="lib-info"><b>${esc(l.name)}</b><code>${esc(l.path)}</code>
        <span class="muted">${l.exists ? `${plural(l.videos, "video")} · ${fmtSize(l.size)}` : `<span class="warn">Folder not found — drive unplugged or moved? Its videos are hidden until it's back.</span>`}</span></div>
      <div class="lib-btns">
        ${l.exists ? `<a class="btn" href="#/folder/${encodeURIComponent(l.id)}">Open</a>` : ""}
        <button class="btn" data-rename="${esc(l.id)}">${ICON.pencil}Rename</button>
        <button class="btn" data-remove="${esc(l.id)}">${ICON.x}Remove</button>
      </div></div>`).join("") || `<p class="muted">No libraries yet.</p>`}</div>
    <button class="btn primary" id="addLib">${ICON.drive}Add a library folder</button>
    <p class="hint" style="margin-top:16px">You can also add one when starting the server: <code>python3 server.py --library /path/to/folder</code> (it's remembered afterwards).</p>`;

  const after = async msg => {
    toast(msg);
    setStatus(await api("/api/status"));   // a rescan is running; the page refreshes when it's done
    librariesPage();
  };
  $("#addLib").onclick = () => folderPicker(async (path, name) => {
    await post("/api/libraries", { path, name });
    await after(`Added “${name || path.split("/").pop()}” — scanning…`);
  });
  view.querySelectorAll("[data-rename]").forEach(b => b.onclick = async () => {
    const l = libraries.find(x => x.id === b.dataset.rename);
    const v = await formDialog({ title: "Rename library", note: `<code>${esc(l.path)}</code>`, fields: [{ name: "name", label: "Name", value: l.name }] });
    if (!v || !v.name) return;
    try { await post(`/api/libraries/${encodeURIComponent(l.id)}`, v); await after("Library renamed"); } catch (err) { toast(err.message); }
  });
  view.querySelectorAll("[data-remove]").forEach(b => b.onclick = async () => {
    const l = libraries.find(x => x.id === b.dataset.remove);
    if (!confirm(`Remove the library “${l.name}” from MeTube?\n\n${l.path}\n\nNothing on disk is deleted or moved — MeTube just stops showing these videos. You can add the folder back any time.`)) return;
    try { await post(`/api/libraries/${encodeURIComponent(l.id)}/remove`); await after(`Removed “${l.name}”`); } catch (err) { toast(err.message); }
  });
}

/* Browse the server's folders (names only) to pick a library. */
function folderPicker(onPick) {
  const d = makeDialog(`<div class="dlg picker">
    <h2>Add a library folder</h2>
    <p class="muted">Pick the folder that holds your downloaded videos. Sub-folders are included automatically.</p>
    <div class="shortcuts" id="pkShort"></div>
    <form class="newfolder" id="pkGo"><input name="path" placeholder="/media/drive/YouTube" autocomplete="off"><button class="btn">Go</button></form>
    <div class="ftree" id="pkList"></div>
    <label class="field"><span>Name in MeTube</span><input id="pkName" placeholder="(folder name)" autocomplete="off"></label>
    <p class="warn" id="pkErr" hidden></p>
    <div class="dlg-actions"><button class="btn" id="pkCancel">Cancel</button><button class="btn primary" id="pkAdd">Add this folder</button></div>
  </div>`);
  let cur = "";
  const load = async path => {
    const r = await api("/api/browse?path=" + encodeURIComponent(path));
    cur = r.path;
    $("#pkGo", d).path.value = r.path;
    $("#pkName", d).placeholder = r.path.split("/").pop() || r.path;
    $("#pkShort", d).innerHTML = r.shortcuts.map(s => `<button class="chip" data-go="${esc(s)}">${esc(s)}</button>`).join("");
    $("#pkList", d).innerHTML = (r.parent ? `<button class="frow" data-go="${esc(r.parent)}">${ICON.up}<span>Up to ${esc(r.parent)}</span></button>` : "") +
      (r.error ? `<p class="warn" style="padding:10px">${esc(r.error)}</p>` : "") +
      r.dirs.map(n => `<button class="frow" data-go="${esc(r.path.replace(/\/$/, "") + "/" + n)}">${ICON.folder}<span>${esc(n)}</span></button>`).join("") +
      (!r.dirs.length && !r.error ? `<p class="muted" style="padding:10px">No sub-folders.</p>` : "");
    $("#pkAdd", d).textContent = `Add “${r.path.split("/").pop() || r.path}”`;
  };
  d.addEventListener("click", e => { const g = e.target.closest("[data-go]"); if (g) load(g.dataset.go); });
  $("#pkGo", d).addEventListener("submit", e => { e.preventDefault(); load(e.target.path.value.trim()); });
  $("#pkCancel", d).onclick = () => d.close();
  $("#pkAdd", d).onclick = async () => {
    const err = $("#pkErr", d);
    try { await onPick(cur, $("#pkName", d).value.trim()); d.close(); }
    catch (e) { err.hidden = false; err.textContent = e.message; }
  };
  load("");
}

/* --------------------------- generic dialogs -------------------------- */

function makeDialog(html) {
  const d = document.createElement("dialog");
  d.innerHTML = html;
  document.body.append(d);
  d.addEventListener("close", () => setTimeout(() => d.remove(), 50));
  d.showModal();
  return d;
}

/* A small form in a dialog. Resolves to {field: value} or null when cancelled. */
function formDialog({ title, note = "", fields, submit = "Save", danger = null }) {
  return new Promise(resolve => {
    const d = makeDialog(`<form class="dlg" method="dialog">
      <h2>${esc(title)}</h2>${note ? `<p class="muted">${note}</p>` : ""}
      ${fields.map(f => `<label class="field"><span>${esc(f.label)}</span>${f.multiline
        ? `<textarea name="${f.name}" rows="3" placeholder="${esc(f.placeholder || "")}">${esc(f.value || "")}</textarea>`
        : `<input name="${f.name}" value="${esc(f.value || "")}" placeholder="${esc(f.placeholder || "")}" autocomplete="off">`}</label>`).join("")}
      <div class="dlg-actions">${danger ? `<button type="button" class="btn danger" data-danger style="margin-right:auto">${esc(danger)}</button>` : ""}
        <button class="btn" value="cancel" formnovalidate>Cancel</button><button class="btn primary" value="ok">${esc(submit)}</button></div>
    </form>`);
    let result = null;
    $("form", d).addEventListener("submit", e => {
      if (e.submitter?.value !== "ok") return;
      result = Object.fromEntries(fields.map(f => [f.name, $(`[name="${f.name}"]`, d).value.trim()]));
    });
    $("[data-danger]", d)?.addEventListener("click", () => { result = { __danger: true }; d.close(); });
    $$("input", d).forEach(i => i.addEventListener("keydown", e => { if (e.key === "Enter") { e.preventDefault(); $('button[value="ok"]', d).click(); } }));
    d.addEventListener("close", () => resolve(result));
    $("input, textarea", d)?.focus();
  });
}

async function editFolder(f) {
  const v = await formDialog({
    title: "Rename folder",
    note: `On disk this folder is <code>${esc(f.key)}</code>. The name and description here are only for MeTube — your files, folder names and info.txt stay exactly as they are, so syncing keeps working.`,
    fields: [
      { name: "name", label: "Display name", value: S.folderMeta[f.key]?.name || "", placeholder: prettyFolder(f.name) },
      { name: "desc", label: "Description", value: S.folderMeta[f.key]?.desc || "", placeholder: f.infoDesc || "What goes in here?", multiline: true },
    ],
    danger: S.folderMeta[f.key] ? "Reset to default" : null,
  });
  if (!v) return;
  const body = v.__danger ? { key: f.key } : { key: f.key, ...v };
  try {
    const r = await post("/api/folder-meta", body);
    const { key, ...m } = r;
    if (Object.keys(m).length) S.folderMeta[key] = m; else delete S.folderMeta[key];
    applyFolderMeta();
    renderSidebarFolders();
    route({ keepScroll: true });
    toast(v.__danger ? "Name reset" : "Folder updated");
  } catch (err) { toast(err.message); }
}

/* Save one or more videos to your playlists. Ticking/unticking applies immediately. */
function openPlaylistDialog(ids) {
  const one = ids.length === 1;
  const d = makeDialog(`<div class="dlg">
    <h2>${one ? "Save to playlist" : `Add ${plural(ids.length, "video")} to a playlist`}</h2>
    <p class="muted">Videos stay in their folders — a playlist just points at them.</p>
    <div class="ftree pl-pick" id="plPick"></div>
    <form class="newfolder" id="plNew"><input name="name" placeholder="New playlist name" autocomplete="off"><button class="btn">${ICON.listAdd}Create</button></form>
    <div class="dlg-actions"><button class="btn primary" id="plDone">Done</button></div>
  </div>`);
  const draw = () => {
    $("#plPick", d).innerHTML = S.userPlaylists.length ? S.userPlaylists.map(p => {
      const have = ids.filter(id => p.items.includes(id)).length;
      const state = have === ids.length ? "all" : have ? "some" : "none";
      return `<label class="frow pl-row"><input type="checkbox" data-pl="${p.id}"${state === "all" ? " checked" : ""}${state === "some" ? " data-some" : ""}>
        ${ICON.list}<span>${esc(p.name)}</span><small>${p.videos.length}</small></label>`;
    }).join("") : `<p class="muted" style="padding:10px">No playlists yet — create one below.</p>`;
    $$("[data-some]", d).forEach(i => i.indeterminate = true);
  };
  $("#plPick", d).addEventListener("change", async e => {
    const box = e.target.closest("[data-pl]"); if (!box) return;
    const p = S.userPlaylists.find(x => x.id === box.dataset.pl);
    try {
      if (box.checked) { await playlistCall(`/api/playlists/${p.id}/add`, { ids }); toast(`Added to “${p.name}”`); }
      else { await playlistCall(`/api/playlists/${p.id}/remove`, { ids }); toast(`Removed from “${p.name}”`); }
    } catch (err) { toast(err.message); }
    draw();
  });
  $("#plNew", d).addEventListener("submit", async e => {
    e.preventDefault();
    const name = e.target.name.value.trim();
    if (!name) return e.target.name.focus();
    try { await playlistCall("/api/playlists", { name, ids }); e.target.name.value = ""; toast(`Saved to new playlist “${name}”`); draw(); }
    catch (err) { toast(err.message); }
  });
  $("#plDone", d).onclick = () => d.close();
  d.addEventListener("close", () => {
    if (/^#\/(playlists?|$)/.test(location.hash) || location.hash === "" || location.hash === "#/") route({ keepScroll: true });
  });
  draw();
}

/* Your playlist page: ordered list with drag-to-reorder and remove. */
function userPlaylistPage(p) {
  const total = p.videos.reduce((n, v) => n + (v.duration || 0), 0);
  const first = p.videos.find(v => !isWatched(v.id)) || p.videos[0];
  const watched = p.videos.filter(v => isWatched(v.id)).length;
  view.innerHTML = `<div class="pl-head">
      <div class="pl-cover">${p.videos[0] ? `<img onload="thumbLoaded(this)" src="/thumb/${encodeURIComponent(p.videos[0].id)}" alt="">` : ICON.list}</div>
      <div>
        <div class="crumbs"><a href="#/playlists">Playlists</a><i>/</i><span>Your playlist</span></div>
        <h1 class="page-title">${esc(p.name)}</h1>
        ${p.description ? `<p class="fdesc">${esc(p.description)}</p>` : ""}
        <p class="page-sub">${plural(p.videos.length, "video")} · ${fmtLong(total)} · ${watched} watched${p.missing ? ` · <span class="warn" title="These videos aren't in the library right now (deleted, or renamed outside MeTube)">${p.missing} missing</span>` : ""}</p>
        <div class="toolbar">
          ${first ? `<a class="btn primary" href="#/watch/${encodeURIComponent(first.id)}?list=${p.key}">▶&nbsp; ${first === p.videos[0] ? "Play all" : "Continue"}</a>` : ""}
          ${p.videos.length > 1 ? `<button class="btn" id="shuffleBtn">⤮&nbsp; Shuffle</button>` : ""}
          <button class="btn" id="editPl">${ICON.pencil}Edit</button>
          <button class="btn" id="delPl">${ICON.trash}Delete</button>
        </div>
      </div>
    </div>
    ${p.videos.length ? `<p class="hint" style="margin:0 0 8px">Drag ${ICON.grip.replace("<svg", '<svg class="inline-ico"')} to reorder.</p><ol class="plist" id="plist">${p.videos.map((v, i) => `
      <li class="prow${isWatched(v.id) ? " is-watched" : ""}" draggable="true" data-id="${esc(v.id)}">
        <span class="grip" title="Drag to reorder">${ICON.grip}</span>
        <span class="pidx">${i + 1}</span>
        <a class="thumb" draggable="false" href="#/watch/${encodeURIComponent(v.id)}?list=${p.key}"><img draggable="false" onload="thumbLoaded(this)" src="/thumb/${encodeURIComponent(v.id)}" alt="" loading="lazy">${v.duration ? `<span class="badge">${fmtDur(v.duration)}</span>` : ""}${pct(v) ? `<span class="bar"><i style="width:${pct(v).toFixed(1)}%"></i></span>` : ""}</a>
        <span class="pinfo"><a class="card-title" draggable="false" href="#/watch/${encodeURIComponent(v.id)}?list=${p.key}">${esc(v.title)}</a>
          <span class="card-meta">${v.channel ? esc(v.channel) + " · " : ""}<a class="folder-link" href="#/folder/${encodeURIComponent(v.folder)}">${ICON.folder}${esc(pathLabel(v.folder))}</a>${isWatched(v.id) ? " · Watched" : ""}</span></span>
        <span class="pbtns"><button class="icon-btn" data-up title="Move up">↑</button><button class="icon-btn" data-down title="Move down">↓</button><button class="icon-btn" data-remove title="Remove from playlist">${ICON.x}</button></span>
      </li>`).join("")}</ol>`
      : `<div class="empty" style="padding:40px 20px">${ICON.list}<h2>This playlist is empty</h2><p>Use <b>Save</b> on any video, the ${ICON.listAdd.replace("<svg", '<svg class="inline-ico"')} button on a thumbnail, or <b>Select → Add to playlist</b> on any folder.</p></div>`}`;

  const saveOrder = async () => {
    const order = $$("#plist .prow").map(li => li.dataset.id);
    const missing = p.items.filter(id => !S.byId.has(id));
    $$("#plist .pidx").forEach((el, i) => el.textContent = i + 1);
    try { await playlistCall(`/api/playlists/${p.id}`, { items: order.concat(missing) }); } catch (err) { toast("Couldn't save order: " + err.message); }
  };

  const list = $("#plist");
  if (list) {
    let dragging = null;
    list.addEventListener("dragstart", e => {
      dragging = e.target.closest(".prow"); if (!dragging) return;
      dragging.classList.add("dragging");
      e.dataTransfer.effectAllowed = "move";
      e.dataTransfer.setData("text/plain", dragging.dataset.id);
    });
    list.addEventListener("dragover", e => {
      if (!dragging) return;
      e.preventDefault();
      const over = e.target.closest(".prow");
      if (!over || over === dragging) return;
      const r = over.getBoundingClientRect();
      over.parentNode.insertBefore(dragging, e.clientY > r.top + r.height / 2 ? over.nextSibling : over);
    });
    list.addEventListener("dragend", () => { if (!dragging) return; dragging.classList.remove("dragging"); dragging = null; saveOrder(); });
    list.addEventListener("click", async e => {
      const li = e.target.closest(".prow"); if (!li) return;
      if (e.target.closest("[data-up]") && li.previousElementSibling) { li.parentNode.insertBefore(li, li.previousElementSibling); saveOrder(); }
      else if (e.target.closest("[data-down]") && li.nextElementSibling) { li.parentNode.insertBefore(li.nextElementSibling, li); saveOrder(); }
      else if (e.target.closest("[data-remove]")) {
        const v = S.byId.get(li.dataset.id);
        const before = [...(S.plByKey.get(p.key)?.items || p.items)];  // current order, incl. any reordering
        await playlistCall(`/api/playlists/${p.id}/remove`, { ids: [li.dataset.id] });
        toast(`Removed “${v?.title || "video"}”`, "Undo", async () => {
          await playlistCall(`/api/playlists/${p.id}`, { items: before });
          route({ keepScroll: true });
        });
        route({ keepScroll: true });
      }
    });
  }

  $("#shuffleBtn") && ($("#shuffleBtn").onclick = () => {
    const ids = p.videos.map(v => v.id);
    for (let i = ids.length - 1; i > 0; i--) { const j = Math.floor(Math.random() * (i + 1)); [ids[i], ids[j]] = [ids[j], ids[i]]; }
    sessionStorage.setItem("ts:shuffle:" + p.key, JSON.stringify(ids));
    location.hash = `#/watch/${encodeURIComponent(ids[0])}?list=${p.key}&shuffle=1`;
  });
  $("#editPl").onclick = async () => {
    const v = await formDialog({ title: "Edit playlist", fields: [{ name: "name", label: "Name", value: p.name }, { name: "description", label: "Description", value: p.description, multiline: true }] });
    if (!v) return;
    if (!v.name) return toast("A playlist needs a name");
    try { await playlistCall(`/api/playlists/${p.id}`, v); route({ keepScroll: true }); } catch (err) { toast(err.message); }
  };
  $("#delPl").onclick = async () => {
    if (!confirm(`Delete the playlist “${p.name}”?\n\nOnly the list is deleted — the videos stay where they are.`)) return;
    await playlistCall(`/api/playlists/${p.id}/delete`);
    toast(`Deleted “${p.name}”`);
    location.hash = "#/playlists";
  };
}

/* ------------------------------ chrome ------------------------------ */

let toastTimer;
function toast(msg, actionLabel, action) {
  const t = $("#toast");
  t.innerHTML = esc(msg) + (actionLabel ? ` <button>${esc(actionLabel)}</button>` : "");
  if (actionLabel) $("button", t).onclick = () => { action(); t.classList.remove("show"); };
  t.classList.add("show");
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => t.classList.remove("show"), actionLabel ? 6000 : 3200);
}

document.addEventListener("click", e => {
  const b = e.target.closest("[data-save-pl]");
  if (!b) return;
  e.preventDefault(); e.stopPropagation();
  openPlaylistDialog([b.dataset.savePl]);
}, true);

document.addEventListener("click", async e => {
  const b = e.target.closest("[data-toggle-watched]");
  if (!b) return;
  e.preventDefault();
  const id = b.dataset.toggleWatched, now = !isWatched(id);
  await saveProgress(id, now ? { watched: true } : { watched: false, position: 0 });
  const v = S.byId.get(id);
  $$(`.card[data-id="${CSS.escape(id)}"]`).forEach(c => c.outerHTML = card(v, { showChannel: !!c.querySelector(".avatar"), showFolder: !!c.querySelector(".folder-link") }));
  toast(now ? "Marked as watched" : "Marked as unwatched");
});

const searchEl = $("#search");
let searchTimer;
searchEl.addEventListener("input", () => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(() => {
    const q = searchEl.value.trim();
    if (q) location.hash = "#/search?q=" + encodeURIComponent(q);
    else if (location.hash.startsWith("#/search")) location.hash = "#/";
  }, 200);
});
document.addEventListener("keydown", e => {
  if (e.key === "/" && !e.target.closest("input, textarea, select")) { e.preventDefault(); searchEl.focus(); searchEl.select(); }
  if (e.key === "Escape" && e.target === searchEl) searchEl.blur();
  if (e.key === "Escape" && Sel.on && !$("dialog[open]")) Sel.exit();
});

$("#menuBtn").onclick = () => $("#sidebar").classList.toggle("open");

$("#rescanBtn").onclick = async () => {
  const b = $("#rescanBtn");
  if (b.classList.contains("spin")) return;
  b.classList.add("spin");
  const before = S.videos.length;
  try {
    await post("/api/rescan");
    let st;
    do { await new Promise(r => setTimeout(r, 700)); st = await api("/api/status"); setStatus(st); } while (st.scanning);
    await loadLibrary();
    const diff = S.videos.length - before;
    toast(diff > 0 ? `Found ${plural(diff, "new video")}` : diff < 0 ? `${plural(-diff, "video")} gone` : "Library is up to date");
    if (!location.hash.startsWith("#/watch/")) route({ keepScroll: true });
  } catch { toast("Rescan failed — is the server running?"); }
  b.classList.remove("spin");
};

/* ------------------------------ router ------------------------------ */

let cleanup = [];
function runCleanup() {
  const c = cleanup.concat(gridCleanup); cleanup = []; gridCleanup = [];
  c.forEach(f => { try { f(); } catch {} });
}

async function route(opts = {}) {
  const y = window.scrollY;
  runCleanup();
  if (Sel.on) Sel.exit();
  $("#sidebar").classList.remove("open");
  if (!S.loaded) {
    try { await loadLibrary(); }
    catch { view.innerHTML = `<div class="empty"><h2>Can't reach the server</h2><p>Start it with <code>python3 server.py</code> and reload.</p></div>`; return; }
  }
  const [path, qs] = (location.hash.slice(1) || "/").split("?");
  const params = new URLSearchParams(qs || "");
  const parts = path.split("/").filter(Boolean).map(decodeURIComponent);
  const page = parts[0] || "home";
  const arg = path.startsWith("/folder/") ? decodeURIComponent(path.slice(8)) : parts[1];

  const navMap = { channel: "channels", playlist: "playlists", folder: "folders" };
  $$("[data-nav]").forEach(a => a.classList.toggle("active", a.dataset.nav === (navMap[page] || page)));
  $$("#sideFolders a").forEach(a => a.classList.toggle("active", page === "folder" && (arg === a.dataset.folder || (arg || "").startsWith(a.dataset.folder + "/"))));
  $$("#sidePlaylists a").forEach(a => a.classList.toggle("active", page === "playlist" && arg === a.dataset.pl));
  if (page === "playlist" && (arg || "").startsWith("u_")) $$("[data-nav]").forEach(a => a.classList.remove("active"));
  if (page !== "search" && document.activeElement !== searchEl) searchEl.value = "";

  const titles = { home: "Home", videos: "All videos", channels: "Channels", playlists: "Playlists", folders: "Folders", tidy: "Tidy up", libraries: "Libraries", feeds: "Feeds" };
  document.title = (titles[page] ? titles[page] + " · " : "") + "MeTube";

  switch (page) {
    case "home": Pages.home(); break;
    case "videos": Pages.videos(); break;
    case "folders": Pages.folders(); break;
    case "folder": await ensureInLibrary(() => S.folders.has(arg ?? "")); Pages.folder(arg ?? ""); document.title = folderLabel(arg ?? "") + " · MeTube"; break;
    case "channels": Pages.channels(); break;
    case "channel": Pages.channel(arg); document.title = (S.chanByKey.get(arg)?.name || "Channel") + " · MeTube"; break;
    case "playlists": Pages.playlists(); break;
    case "playlist": Pages.playlist(arg); document.title = (S.plByKey.get(arg)?.name || "Playlist") + " · MeTube"; break;
    case "tidy": await Pages.tidy(); break;
    case "libraries": await librariesPage(); break;
    case "feeds": await feedsPage(arg || null); break;
    case "search": searchEl.value = params.get("q") || ""; Pages.search(params.get("q") || ""); break;
    case "watch": await Pages.watch(arg, params); document.title = (S.byId.get(arg)?.title || "Watch") + " · MeTube"; break;
    default: notFound();
  }
  window.scrollTo(0, opts.keepScroll ? y : 0);
}

window.addEventListener("hashchange", () => route());
route();
