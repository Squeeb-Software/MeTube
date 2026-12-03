"use strict";
/* ===================================================================== *
 *  Download dialog: paste links, pick a folder, watch yt-dlp work.
 *  Uses helpers from app.js ($, esc, S, post, api, toast, makeDialog …).
 * ===================================================================== */

const DL_ICON = `<svg viewBox="0 0 24 24"><path d="M12 4v11M7 10l5 5 5-5M5 20h14"/></svg>`;
const DL_STATUS = {
  queued: ["Queued", "muted"], running: ["Downloading", "run"], waiting: ["Retrying soon", "warn"],
  done: ["Done", "ok"], partial: ["Done, with errors", "warn"], failed: ["Failed", "bad"],
  cancelled: ["Cancelled", "muted"], interrupted: ["Interrupted", "warn"],
};

function dlKind(url) {
  let u;
  try { u = new URL(url); } catch { return null; }
  if (!/^https?:$/.test(u.protocol)) return null;
  const yt = /(^|\.)youtube\.com$|(^|\.)youtu\.be$/.test(u.hostname);
  if (yt) {
    if (u.pathname.startsWith("/playlist") && u.searchParams.get("list")) return "playlist";
    if (/^\/(@[^/]+|channel\/|c\/|user\/)/.test(u.pathname)) return "channel";
    const list = u.searchParams.get("list");
    if (list && !list.startsWith("RD") && (u.searchParams.get("v") || u.hostname.endsWith("youtu.be"))) return "video_in_playlist";
  }
  return "video";
}

/* Folders whose name suggests where playlists/channels usually go (e.g. playlist_dl, channel_dl). */
function conventionFolder(kind) {
  const want = kind === "playlist" ? /^(playlist|platlist)s?(_dl)?$/i : /^channels?(_dl)?$/i;
  return [...S.folders.values()].find(f => !f.virtual && want.test(f.name))?.key;
}

function updateDlBadge(st) {
  const d = st.downloads || {};
  const b = $("#dlBadge"), btn = $("#dlBtn");
  if (!b) return;
  b.hidden = !d.active && !d.failed_recent;
  b.textContent = d.active ? (d.percent != null ? Math.round(d.percent) + "%" : d.active) : "!";
  b.className = "dl-badge" + (d.active ? "" : " bad");
  btn.title = d.active ? `${plural(d.active, "download")} in progress` : d.failed_recent ? "A download failed — click for details" : "Download videos with yt-dlp";
}
window.updateDlBadge = updateDlBadge;

let dlPoll = null;

function openDownloadDialog(prefill = "") {
  if ($("dialog.dl-dialog[open]")) { if (prefill) { $("#dlUrl").value = prefill; $("#dlUrl").dispatchEvent(new Event("input")); } return; }
  const d = makeDialog(`<div class="dlg dl-dlg">
    <div class="dl-top"><h2>${DL_ICON} Download</h2><div id="dlTool" class="dl-tool"></div></div>
    <form id="dlForm" class="dl-form" autocomplete="off">
      <textarea id="dlUrl" rows="2" placeholder="Paste a YouTube video, playlist or channel link — or several, one per line"></textarea>
      <div id="dlKind" class="dl-kind"></div>
      <div class="dl-grid">
        <div class="dl-col">
          <div class="dl-label">Save into <span id="dlDestHint" class="hint"></span></div>
          <input type="search" id="dlFolderQ" placeholder="Filter folders…">
          <div class="ftree dl-tree" id="dlTree"></div>
          <label class="switch" id="dlSubWrap" hidden><input type="checkbox" id="dlSub" checked><span id="dlSubLabel">Make a sub-folder named after it</span></label>
        </div>
        <div class="dl-col">
          <label class="field"><span>Quality</span><select id="dlQuality">
            <option value="best">Best available</option><option value="2160">Up to 4K</option><option value="1080">Up to 1080p</option>
            <option value="720">Up to 720p</option><option value="480">Up to 480p (small files)</option></select></label>
          <label class="switch"><input type="checkbox" id="dlSubs">English subtitles</label>
          <label class="switch"><input type="checkbox" id="dlSide">Save info &amp; thumbnail files <span class="hint">(titles, chapters, descriptions)</span></label>
          <details class="dl-adv" id="dlAdv"><summary>If downloads fail…</summary>
            <label class="field"><span>Use YouTube login cookies from</span><select id="dlCookies">
              <option value="">Nobody (default)</option><option value="firefox">Firefox</option><option value="librewolf">LibreWolf</option>
              <option value="chrome">Chrome</option><option value="chromium">Chromium</option><option value="brave">Brave</option>
              <option value="vivaldi">Vivaldi</option><option value="opera">Opera</option><option value="edge">Edge</option></select></label>
            <p class="hint">Fixes “confirm you're not a bot” and age-restricted videos. You need to be logged in to YouTube in that browser; cookies are read locally by yt-dlp and never leave your computer.</p>
          </details>
        </div>
      </div>
      <p class="warn" id="dlErr" hidden></p>
      <div class="dl-actions"><button class="btn primary" id="dlGo" disabled>${DL_ICON}<span>Download</span></button></div>
    </form>
    <div class="dl-jobs-head"><h3>Downloads</h3><button class="btn ghost-x" id="dlClear" title="Remove finished and cancelled downloads from this list">Clear finished</button></div>
    <div id="dlJobs" class="dl-jobs"></div>
    <div class="dlg-actions"><button class="btn" id="dlClose">Close</button></div>
  </div>`);
  d.classList.add("dl-dialog");

  // ---- remembered settings
  const pref = LS.get("dl", { quality: "best", subs: true, side: true, cookies: "" });
  $("#dlQuality", d).value = pref.quality;
  $("#dlSubs", d).checked = pref.subs;
  $("#dlSide", d).checked = pref.side;
  $("#dlCookies", d).value = pref.cookies || "";
  if (pref.cookies) $("#dlAdv", d).open = true;
  const savePref = () => LS.set("dl", { quality: $("#dlQuality", d).value, subs: $("#dlSubs", d).checked, side: $("#dlSide", d).checked, cookies: $("#dlCookies", d).value });
  ["#dlQuality", "#dlSubs", "#dlSide", "#dlCookies"].forEach(s => $(s, d).addEventListener("change", savePref));

  // ---- link detection
  let kind = null, playlistChoice = LS.get("dl:vip", "video"), chosen = null, userPicked = false;
  const urls = () => $("#dlUrl", d).value.split(/\s+/).map(s => s.trim()).filter(Boolean);
  const effMode = () => kind === "video_in_playlist" ? (playlistChoice === "playlist" ? "playlist" : "video") : kind;
  const onUrl = () => {
    const list = urls();
    const kinds = list.map(dlKind);
    const bad = list.filter((u, i) => !kinds[i]);
    kind = kinds.find(Boolean) || null;
    if (list.length > 1 && new Set(kinds.filter(Boolean)).size > 1) kind = "mixed";
    const box = $("#dlKind", d);
    if (!list.length) box.innerHTML = "";
    else if (bad.length) box.innerHTML = `<span class="chip bad">That doesn't look like a link — paste the full address, starting with https://</span>`;
    else if (kind === "video_in_playlist") box.innerHTML = `<span class="chip">This video is part of a playlist</span>
        <div class="seg" id="vipSeg"><button type="button" data-v="video" class="${playlistChoice !== "playlist" ? "on" : ""}">Just this video</button><button type="button" data-v="playlist" class="${playlistChoice === "playlist" ? "on" : ""}">The whole playlist</button></div>`;
    else box.innerHTML = `<span class="chip on">${{ video: "Video", playlist: "Playlist", channel: "Whole channel", mixed: "Several kinds of links" }[kind] || "Link"}${list.length > 1 ? ` × ${list.length}` : ""}</span>${kind === "channel" ? `<span class="hint">Downloads every upload — can be large.</span>` : ""}`;
    $("#vipSeg", d)?.addEventListener("click", e => {
      const b = e.target.closest("button"); if (!b) return;
      playlistChoice = b.dataset.v; LS.set("dl:vip", playlistChoice); onUrl();
    });
    const mode = effMode();
    const multi = mode === "playlist" || mode === "channel";
    $("#dlSubWrap", d).hidden = !multi;
    $("#dlSubLabel", d).textContent = `Make a sub-folder named after the ${mode === "channel" ? "channel" : "playlist"}`;
    if (!userPicked) {
      chosen = (multi && conventionFolder(mode)) || LS.get("dl:folder", null);
      if (!chosen || !S.folders.has(chosen) || S.folders.get(chosen).virtual) chosen = S.multi ? S.folders.get("")?.children[0]?.key : S.rootKey;
      drawTree(true);
    }
    $("#dlDestHint", d).textContent = multi ? "" : "";
    $("#dlGo", d).disabled = !list.length || !!bad.length || !chosen;
    $("#dlGo span", d).textContent = list.length > 1 ? `Download ${list.length}` : mode === "playlist" ? "Download playlist" : mode === "channel" ? "Download channel" : "Download";
  };
  $("#dlUrl", d).addEventListener("input", onUrl);
  $("#dlUrl", d).addEventListener("keydown", e => { if (e.key === "Enter" && (e.ctrlKey || !e.shiftKey) && !$("#dlGo", d).disabled) { e.preventDefault(); $("#dlForm", d).requestSubmit(); } });

  // ---- folder tree
  const drawTree = (scroll) => {
    const q = $("#dlFolderQ", d).value.trim().toLowerCase();
    const all = [...S.folders.values()].filter(f => !f.virtual && (f.key.split("/")[1] || "").toLowerCase() !== "archived")
      .sort((a, b) => a.key.localeCompare(b.key, undefined, { sensitivity: "base", numeric: true }));
    $("#dlTree", d).innerHTML = all.filter(f => !q || (f.key + " " + pathLabel(f.key)).toLowerCase().includes(q)).map(f =>
      `<button type="button" class="frow${f.key === chosen ? " on" : ""}" data-k="${esc(f.key)}" style="padding-left:${10 + (q ? 0 : (f.key.split("/").length - 1) * 16)}px">
        ${f.library ? ICON.drive : ICON.folder}<span>${esc(f.library ? (S.multi ? f.display : "Library (top level)") : q ? pathLabel(f.key) : f.display)}</span><small>${f.total || ""}</small></button>`).join("")
      || `<p class="muted" style="padding:10px">No folders match.</p>`;
    if (scroll) $(".frow.on", d)?.scrollIntoView({ block: "center" });
  };
  $("#dlFolderQ", d).addEventListener("input", () => drawTree(false));
  $("#dlTree", d).addEventListener("click", e => {
    const r = e.target.closest(".frow"); if (!r) return;
    chosen = r.dataset.k; userPicked = true; drawTree(false); onUrl();
  });

  // ---- start
  $("#dlForm", d).addEventListener("submit", async e => {
    e.preventDefault();
    const err = $("#dlErr", d); err.hidden = true;
    const list = urls();
    const mode = effMode();
    const go = $("#dlGo", d); go.disabled = true;
    try {
      const r = await post("/api/downloads", {
        urls: list, mode: kind === "mixed" ? null : mode, folder: chosen,
        subfolder: $("#dlSub", d).checked, quality: $("#dlQuality", d).value,
        subs: $("#dlSubs", d).checked, sidecars: $("#dlSide", d).checked, cookies: $("#dlCookies", d).value || null,
      });
      if (mode === "video") LS.set("dl:folder", chosen);
      $("#dlUrl", d).value = ""; userPicked = false; onUrl();
      if (r.errors.length) { err.hidden = false; err.textContent = r.errors.join("\n"); }
      toast(`Queued ${plural(r.added, "download")}`);
      setStatus(await api("/api/status"));
      refreshJobs();
    } catch (ex) { err.hidden = false; err.textContent = ex.message; }
    go.disabled = false;
  });

  // ---- yt-dlp status / update
  const drawTool = y => {
    const t = $("#dlTool", d);
    if (!y.installed) {
      t.innerHTML = `<span class="chip bad">yt-dlp not installed</span>`;
      $("#dlErr", d).hidden = false;
      $("#dlErr", d).innerHTML = `yt-dlp isn't installed. In a terminal run <code>pipx install "yt-dlp[default]"</code>, then reopen this window.`;
      return;
    }
    const old = y.age_days != null && y.age_days > 45;
    t.innerHTML = `<span class="chip${old ? " warn" : ""}" title="${esc(y.path)}${y.js_runtime ? "\nJS runtime: " + esc(y.js_runtime) : ""}">yt-dlp ${esc(y.version || "?")}${old ? ` · ${y.age_days} days old` : ""}</span>
      <button type="button" class="btn ghost-x" id="dlUpdate">Update yt-dlp</button>`;
    if (!y.ffmpeg) t.insertAdjacentHTML("beforeend", `<span class="chip warn" title="Without ffmpeg only single-file formats can be downloaded (usually 720p max)">no ffmpeg</span>`);
    if (!y.js_runtime) t.insertAdjacentHTML("beforeend", `<span class="chip warn" title="yt-dlp needs deno or node for YouTube; install deno (deno.com) for reliable downloads">no JS runtime</span>`);
    $("#dlUpdate", d).onclick = () => runUpdate($("#dlUpdate", d));
  };

  // ---- jobs list
  let lastJson = "";
  async function refreshJobs() {
    let r;
    try { r = await api("/api/downloads"); } catch { return; }
    if (!d.open) return;
    drawTool(r.ytdlp);
    const json = JSON.stringify(r.jobs);
    if (json === lastJson && !r.jobs.some(j => j.status === "waiting")) return;   // waiting jobs show a countdown
    lastJson = json;
    const openLogs = new Set($$("details.dl-log[open]", d).map(x => x.dataset.id));
    const box = $("#dlJobs", d);
    const jobs = [...r.jobs].reverse();
    box.innerHTML = jobs.length ? jobs.map(j => jobHTML(j, openLogs.has(j.id))).join("") : `<p class="muted">Nothing yet — paste a link above.</p>`;
    $("#dlClear", d).hidden = !jobs.some(j => ["done", "cancelled", "partial"].includes(j.status));
  }
  refreshJobs();
  dlPoll = setInterval(refreshJobs, 1000);

  $("#dlJobs", d).addEventListener("click", async e => {
    const b = e.target.closest("[data-act]"); if (!b) return;
    const { act, id } = b.dataset;
    if (act === "update") return runUpdate(b);
    if (act === "cookies") { $("#dlAdv", d).open = true; $("#dlCookies", d).focus(); return; }
    if (act === "link") { d.close(); return; }
    b.disabled = true;
    try { await post(`/api/downloads/${id}/${act}`); } catch (ex) { toast(ex.message); }
    lastJson = ""; refreshJobs();
  });
  $("#dlJobs", d).addEventListener("toggle", async e => {
    const det = e.target.closest?.("details.dl-log");
    if (!det || !det.open) return;
    try { det.querySelector("pre").textContent = await (await fetch(`/api/downloads/${det.dataset.id}/log`)).text(); } catch {}
    const pre = det.querySelector("pre"); pre.scrollTop = pre.scrollHeight;
  }, true);
  $("#dlClear", d).onclick = async () => { await post("/api/downloads/clear"); lastJson = ""; refreshJobs(); };
  $("#dlClose", d).onclick = () => d.close();
  d.addEventListener("close", () => { clearInterval(dlPoll); dlPoll = null; });

  async function runUpdate(btn) {
    btn.disabled = true; btn.textContent = "Updating…";
    try {
      const r = await post("/api/ytdlp/update");
      const msg = r.ok ? (r.before === r.after ? `yt-dlp is already the newest version (${r.after}).` : `Updated yt-dlp ${r.before} → ${r.after}. Retry any failed downloads.`) : "Update didn't work — see the output.";
      formDialog({ title: "Update yt-dlp", note: `${esc(msg)}<pre class="dl-pre">${esc(r.output)}</pre>`, fields: [], submit: "OK" });
      Handler_refreshTool();
    } catch (ex) { toast("Update failed: " + ex.message); }
    btn.disabled = false; btn.textContent = "Update yt-dlp";
  }
  function Handler_refreshTool() { lastJson = ""; refreshJobs(); }

  $("#dlUrl", d).value = prefill;
  onUrl();
  $("#dlUrl", d).focus();
}

function jobHTML(j, logOpen) {
  const [label, cls] = DL_STATUS[j.status] || [j.status, "muted"];
  const name = j.title || j.current || j.url;
  const active = ["running", "queued", "waiting"].includes(j.status);
  const waitS = j.status === "waiting" ? Math.max(0, Math.round(j.wait_until - Date.now() / 1000)) : 0;
  const progress = j.status === "running" ? `<div class="progress"><i style="width:${(j.percent || 0).toFixed(1)}%"></i></div>
      <div class="dl-meta">${j.items ? `Video ${j.item} of ${j.items}${j.current ? ` · ${esc(j.current)}` : ""} · ` : ""}${(j.percent || 0).toFixed(1)}%${j.speed ? ` · ${esc(j.speed)}` : ""}${j.eta ? ` · ${esc(j.eta)} left` : ""}${j.attempt > 1 ? ` · attempt ${j.attempt}` : ""}</div>` : "";
  const err = j.error && !["running", "cancelled", "queued"].includes(j.status) ?`<div class="dl-error ${j.status === "partial" || j.status === "waiting" ? "soft" : ""}">
      <b>${esc(j.error.title)}</b><span>${esc(j.error.hint)}</span>
      ${j.status === "waiting" ? `<span class="muted">Trying again in ${waitS}s (attempt ${j.attempt + 1}).</span>` : ""}
      <div class="row-btns">
        ${j.error.code === "outdated" || (j.error.code === "unknown" && j.status === "failed") ? `<button class="btn primary" data-act="update">Update yt-dlp</button>` : ""}
        ${["bot_check", "age", "members"].includes(j.error.code) ? `<button class="btn" data-act="cookies">Choose browser cookies</button>` : ""}
      </div>
      ${j.item_errors?.length ? `<details class="dl-items"><summary>${plural(j.item_errors.length, "video")} failed</summary>${j.item_errors.map(x => `<div class="trow"><code>${esc(x.id)}</code><span class="tname" title="${esc(x.message)}">${esc(x.title)} — ${esc(x.message)}</span></div>`).join("")}</details>` : ""}
    </div>` : "";
  const watch = j.video_ids?.length === 1 ? `<a class="btn primary" data-act="link" href="#/watch/${encodeURIComponent(j.video_ids[0])}">▶ Watch</a>` : "";
  const open = (j.status === "done" || j.status === "partial") && j.file_count ? `<a class="btn" data-act="link" href="#/folder/${encodeURIComponent(j.result_folder)}">${ICON.folder}Open folder</a>` : "";
  return `<div class="dl-job ${cls}">
    <div class="dl-job-top">
      <span class="dl-status ${cls}">${active && j.status === "running" ? `<i class="dot"></i>` : ""}${label}</span>
      <span class="dl-title" title="${esc(j.url)}">${esc(name)}</span>
      <span class="dl-dest">${ICON.folder}${esc(pathLabel(j.result_folder || j.folder))}</span>
    </div>
    ${progress}
    ${j.status === "done" ? `<div class="dl-meta">${j.file_count > 1 ? `${j.file_count} videos saved` : "Saved"}${j.warning ? ` · <span class="warn">${esc(j.warning)}</span>` : ""}</div>` : ""}
    ${err}
    <div class="dl-job-btns">
      ${watch}${open}
      ${active ? `<button class="btn" data-act="cancel" data-id="${j.id}">Cancel</button>` : ""}
      ${j.status === "partial" ? `<button class="btn" data-act="retry-failed" data-id="${j.id}">Retry failed items</button>` : ""}
      ${["failed", "cancelled", "interrupted", "partial"].includes(j.status) ? `<button class="btn" data-act="retry" data-id="${j.id}">${j.status === "partial" ? "Retry all" : "Retry"}</button>` : ""}
      ${!active ? `<button class="btn ghost-x" data-act="remove" data-id="${j.id}" title="Remove from this list (files are kept)">${ICON.x}</button>` : ""}
      <details class="dl-log" data-id="${j.id}"${logOpen ? " open" : ""}><summary>Log</summary><pre>${esc((j.log_tail || []).join("\n"))}</pre></details>
    </div>
  </div>`;
}

$("#dlBtn").onclick = () => openDownloadDialog();

// Paste a link anywhere on the page (outside a text box) to start a download.
document.addEventListener("paste", e => {
  if (e.target.closest?.("input, textarea, [contenteditable]")) return;
  const text = (e.clipboardData?.getData("text") || "").trim();
  if (/^https?:\/\/\S+$/m.test(text) && dlKind(text.split(/\s+/)[0])) { e.preventDefault(); openDownloadDialog(text); }
});
