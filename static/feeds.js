"use strict";
/* ===================================================================== *
 *  Feeds: follow YouTube / Invidious RSS feeds, preview new videos,
 *  download them or open them online. Uses helpers from app.js.
 * ===================================================================== */

const RSS_ICON = `<svg viewBox="0 0 24 24"><path d="M5 5a14 14 0 0 1 14 14M5 11a8 8 0 0 1 8 8"/><circle cx="6" cy="18" r="1.5"/></svg>`;
const EXT_ICON = `<svg viewBox="0 0 24 24"><path d="M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5"/></svg>`;
const RELOAD_ICON = `<svg viewBox="0 0 24 24"><path d="M20 12a8 8 0 1 1-2.3-5.6M20 4v5h-5"/></svg>`;

let feedState = { feeds: [], items: [] };

function hostOf(url) { try { return new URL(url).hostname.replace(/^www\./, ""); } catch { return ""; } }

async function feedsPage(selected) {
  view.innerHTML = `<div class="page-sub">Loading feeds…</div>`;
  try { feedState = await api("/api/feeds"); } catch (e) { view.innerHTML = `<div class="empty"><h2>Couldn't load feeds</h2><p>${esc(e.message)}</p></div>`; return; }
  if (!location.hash.startsWith("#/feeds")) return;
  renderFeeds(selected);
  // Refresh in the background if the cached items are older than 15 minutes.
  const stale = feedState.feeds.some(f => !f.last_fetch || Date.now() / 1000 - f.last_fetch > 900);
  if (stale && !feedState.refreshing) refreshFeeds(null, true);
  else if (feedState.refreshing) watchRefresh(selected);
}

async function refreshFeeds(fid, quiet) {
  try { await post(fid ? `/api/feeds/${fid}/refresh` : "/api/feeds/refresh"); } catch (e) { return toast(e.message); }
  if (!quiet) toast("Checking for new videos…");
  watchRefresh(currentFeedSel());
}

let feedPoll = null;
function watchRefresh(sel) {
  clearInterval(feedPoll);
  $("#feedsRefresh")?.classList.add("spin");
  let n = 0;
  feedPoll = setInterval(async () => {
    if (!location.hash.startsWith("#/feeds") || ++n > 60) { clearInterval(feedPoll); return; }
    let st; try { st = await api("/api/feeds"); } catch { return; }
    if (!st.refreshing) {
      clearInterval(feedPoll);
      const newCount = st.items.length - feedState.items.length;
      feedState = st;
      renderFeeds(sel, true);
      const errs = st.feeds.filter(f => f.error).length;
      toast(errs ? `${plural(errs, "feed")} couldn't be updated` : newCount > 0 ? `${plural(newCount, "new video")}` : "Feeds are up to date");
    }
  }, 1500);
  cleanup.push(() => clearInterval(feedPoll));
}

const currentFeedSel = () => (location.hash.match(/^#\/feeds\/([^?]+)/) || [])[1] || null;

function renderFeeds(sel, keepScroll) {
  const y = window.scrollY;
  const { feeds, items } = feedState;
  const feed = sel ? feeds.find(f => f.id === sel) : null;
  const inLib = new Map(S.videos.filter(v => v.yt_id).map(v => [v.yt_id, v.id]));
  const opts = LS.get("feedOpts", { hideLib: false, hideShorts: false });
  const byFeed = Object.fromEntries(feeds.map(f => [f.id, f]));

  view.innerHTML = `<div class="feeds-head">
      <h1 class="page-title">${RSS_ICON} Feeds</h1>
      <button class="btn" id="feedsRefresh" title="Check all feeds for new videos">${RELOAD_ICON}<span>Refresh</span></button>
    </div>
    <form class="feed-add" id="feedAdd" autocomplete="off">
      <input name="url" placeholder="Paste a YouTube channel or playlist link, a YouTube RSS link, or an Invidious feed link">
      <button class="btn primary">${RSS_ICON}Add feed</button>
    </form>
    <p class="hint feed-help">Works with YouTube channel pages (<code>youtube.com/@name</code>), playlists, YouTube RSS links, and Invidious feeds — including your private subscriptions feed (Invidious → Settings → “Subscriptions” → RSS link, the one with <code>?token=</code>). Tokens are stored only on this computer and hidden on screen.</p>
    <p class="warn" id="feedErr" hidden></p>
    ${feeds.length ? `<div class="feed-tabs">
      <a href="#/feeds" class="feed-tab${!sel ? " on" : ""}">All feeds <small>${items.length}</small></a>
      ${feeds.map(f => `<a href="#/feeds/${f.id}" class="feed-tab${sel === f.id ? " on" : ""}${f.error ? " err" : ""}" title="${esc(f.error ? f.error.title : f.url)}">
        ${f.refreshing ? `<i class="dot"></i>` : f.error ? `<b class="err-dot">!</b>` : ""}${esc(f.name)} <small>${f.count}</small></a>`).join("")}
    </div>` : ""}
    ${feed ? `<div class="feed-info">
        <div><b>${esc(feed.name)}</b><code>${esc(feed.url)}</code>
          <span class="muted">${feed.last_fetch ? `Checked ${esc(ago(new Date(feed.last_fetch * 1000)))}` : "Not checked yet"}</span></div>
        <div class="row-btns">
          <button class="btn" data-fact="refresh">${RELOAD_ICON}Refresh</button>
          <button class="btn" data-fact="rename">${ICON.pencil}Rename</button>
          <button class="btn" data-fact="remove">${ICON.x}Remove</button>
        </div>
      </div>` : ""}
    ${(feed ? [feed] : feeds).filter(f => f.error).map(f => `<div class="dl-error"><b>${esc(f.name)}: ${esc(f.error.title)}</b><span>${esc(f.error.hint || "")}</span>
       <span class="muted">Showing the videos from the last successful check.</span></div>`).join("")}
    ${feeds.length ? `<div class="toolbar">
      <input type="search" id="feedQ" class="feed-search" placeholder="Filter by title or creator…" value="${esc(LS.get("feedQ", ""))}">
      <label class="switch"><input type="checkbox" id="hideLib"${opts.hideLib ? " checked" : ""}>Hide ones I already have</label>
      <label class="switch"><input type="checkbox" id="hideShorts"${opts.hideShorts ? " checked" : ""}>Hide Shorts</label>
      <span class="count" id="feedCount"></span>
    </div><div class="grid" id="feedGrid"></div>`
    : `<div class="empty">${RSS_ICON}<h2>No feeds yet</h2><p>Add a feed above to see new videos from channels you follow — then download the ones you want to keep.</p></div>`}`;

  const draw = () => {
    const q = ($("#feedQ")?.value || "").trim().toLowerCase();
    LS.set("feedQ", q);
    const o = { hideLib: $("#hideLib")?.checked, hideShorts: $("#hideShorts")?.checked };
    LS.set("feedOpts", o);
    const list = items
      .filter(i => !sel || i.feed === sel)
      .filter(i => !q || (i.title + " " + i.author).toLowerCase().includes(q))
      .filter(i => !o.hideLib || !inLib.has(i.video_id))
      .filter(i => !o.hideShorts || !i.short)
      .sort((a, b) => (b.published || 0) - (a.published || 0));
    // the same video can be in several feeds (e.g. a channel feed and the subscriptions feed)
    const seen = new Set();
    const uniq = list.filter(i => { const k = i.video_id || i.key; if (seen.has(k)) return false; seen.add(k); return true; });
    $("#feedCount").textContent = plural(uniq.length, "video");
    gridCleanup.forEach(fn => fn()); gridCleanup = [];
    if (!uniq.length) { $("#feedGrid").innerHTML = `<p class="page-sub">Nothing to show${q ? " for that filter" : ""}.</p>`; return; }
    pagedGrid($("#feedGrid"), uniq, i => feedCard(i, inLib.get(i.video_id), byFeed[i.feed]), 48);
  };
  if ($("#feedGrid")) {
    $("#feedQ").addEventListener("input", draw);
    $("#hideLib").addEventListener("change", draw);
    $("#hideShorts").addEventListener("change", draw);
    draw();
  }

  $("#feedAdd").addEventListener("submit", async e => {
    e.preventDefault();
    const url = e.target.url.value.trim();
    if (!url) return e.target.url.focus();
    const btn = $("button", e.target), err = $("#feedErr");
    btn.disabled = true; btn.innerHTML = `${RSS_ICON}Checking…`; err.hidden = true;
    try {
      const r = await post("/api/feeds", { url });
      toast(`Feed added — ${plural(r.items, "video")}`);
      feedState = await api("/api/feeds");
      location.hash = `#/feeds/${r.id}`;
    } catch (ex) {
      err.hidden = false; err.textContent = ex.message + (ex.hint ? " — " + ex.hint : "");
    }
    btn.disabled = false; btn.innerHTML = `${RSS_ICON}Add feed`;
  });
  $("#feedsRefresh").onclick = () => refreshFeeds(sel);
  view.querySelectorAll("[data-fact]").forEach(b => b.onclick = async () => {
    const act = b.dataset.fact;
    if (act === "refresh") return refreshFeeds(feed.id);
    if (act === "rename") {
      const v = await formDialog({ title: "Rename feed", fields: [{ name: "name", label: "Name", value: feed.name, placeholder: feed.title || "" }] });
      if (!v) return;
      await post(`/api/feeds/${feed.id}/rename`, v);
    }
    if (act === "remove") {
      if (!confirm(`Remove the feed “${feed.name}”?\n\nVideos you downloaded from it stay in your library.`)) return;
      await post(`/api/feeds/${feed.id}/remove`);
      location.hash = "#/feeds";
      return;
    }
    feedState = await api("/api/feeds");
    renderFeeds(sel, true);
  });
  if (keepScroll) window.scrollTo(0, y);
}

function feedCard(i, localId, feed) {
  const date = i.published ? new Date(i.published * 1000) : null;
  const online = i.link || i.youtube_url;
  const host = hostOf(online);
  const ytAlt = i.youtube_url && host !== "youtube.com" ? i.youtube_url : null;
  const thumb = i.thumb ? `/feedthumb?u=${encodeURIComponent(i.thumb)}` : "";
  return `<div class="card feed-card${localId ? " is-local" : ""}">
    <a class="thumb" href="${localId ? `#/watch/${encodeURIComponent(localId)}` : esc(online)}" ${localId ? "" : `target="_blank" rel="noopener noreferrer"`}>
      ${thumb ? `<img onload="thumbLoaded(this)" src="${thumb}" alt="" loading="lazy" decoding="async">` : ""}
      ${localId ? `<span class="watched-mark">${ICON.check}In library</span>` : ""}
      ${i.short ? `<span class="badge">Short</span>` : ""}
    </a>
    <div class="card-body">
      ${avatar(i.author || "?", i.author)}
      <div style="min-width:0">
        <a class="card-title" href="${esc(online)}" target="_blank" rel="noopener noreferrer" title="${esc(i.title)}">${esc(i.title)}</a>
        <div class="card-meta">${esc(i.author || "")}</div>
        <div class="card-meta">${[i.views != null ? fmtCount(i.views) + " views" : "", esc(ago(date)), feed && feedState.feeds.length > 1 ? esc(feed.name) : ""].filter(Boolean).join(" · ")}</div>
      </div>
    </div>
    <div class="feed-actions">
      ${localId ? `<a class="btn primary" href="#/watch/${encodeURIComponent(localId)}">▶ Watch</a>`
        : `<button class="btn primary" data-dl="${esc(i.key)}">${DL_ICON}Download</button>`}
      <a class="btn" href="${esc(online)}" target="_blank" rel="noopener noreferrer" title="Open on ${esc(host)}">${EXT_ICON}${esc(host === "youtube.com" ? "YouTube" : host || "Open")}</a>
      ${ytAlt ? `<a class="btn ghost-x" href="${esc(ytAlt)}" target="_blank" rel="noopener noreferrer" title="Open on YouTube">YouTube</a>` : ""}
    </div>
  </div>`;
}

// Download from a feed card: open the Download window with the link filled in.
document.addEventListener("click", e => {
  const b = e.target.closest("[data-dl]");
  if (!b) return;
  const item = feedState.items.find(i => i.key === b.dataset.dl);
  if (!item) return;
  openDownloadDialog(item.youtube_url || item.link);
});
