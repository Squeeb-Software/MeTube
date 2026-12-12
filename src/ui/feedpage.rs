//! The Feeds page: YouTube / Invidious RSS feeds with download and open-online buttons.

use super::cards::*;
use super::thumbs::Src;
use super::widgets::*;
use super::{App, Queue};
use crate::feeds::{Feed, FeedItem};
use crate::util::*;
use gtk::prelude::*;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::Ordering;

/// YouTube IDs you already have -> video id in the library.
fn have_map(app: &App) -> HashMap<String, String> {
    app.core.lib.read().videos.values().filter_map(|v| v.yt_id.clone().map(|y| (y, v.id.clone()))).collect()
}

pub fn new_feed_items(app: &App, n: usize) -> Vec<FeedItem> {
    let have = have_map(app);
    let mut items: Vec<FeedItem> = app.core.feeds.store.read(|s| s.feeds.iter().flat_map(|f| f.items.iter().cloned()).collect());
    items.retain(|i| !i.short && i.video_id.as_ref().map(|v| !have.contains_key(v)).unwrap_or(true));
    items.sort_by(|a, b| b.published.unwrap_or(0.0).total_cmp(&a.published.unwrap_or(0.0)));
    let mut seen = HashSet::new();
    items.retain(|i| seen.insert(i.key.clone()));
    items.truncate(n);
    items
}

pub fn feed_card(app: &Rc<App>, it: &FeedItem) -> gtk::Widget {
    let have = it.video_id.as_ref().and_then(|v| have_map(app).get(v).cloned());
    let card = vbox(6);
    card.set_size_request(THUMB_W, -1);
    let ov = match &it.thumb {
        Some(u) => thumb_frame(app, Src::Url(u.clone()), THUMB_W, THUMB_H).0,
        None => {
            let f = gtk::EventBox::new();
            f.set_size_request(THUMB_W, THUMB_H);
            add_class(&f, "mt-thumb");
            let o = gtk::Overlay::new();
            o.add(&f);
            o
        }
    };
    if have.is_some() {
        let b = label("IN LIBRARY", &["mt-badge", "mt-badge-blue"]);
        b.set_halign(gtk::Align::Start);
        b.set_valign(gtk::Align::End);
        ov.add_overlay(&b);
    }
    if it.short {
        let b = label("SHORT", &["mt-badge", "mt-badge-red"]);
        b.set_halign(gtk::Align::End);
        b.set_valign(gtk::Align::Start);
        ov.add_overlay(&b);
    }
    card.pack_start(&ov, false, false, 0);
    let t = wrap_label(&it.title, 2, 34, &["mt-card-title"]);
    t.set_tooltip_text(Some(&it.title));
    card.pack_start(&t, false, false, 0);
    let a = label(&it.author, &["mt-dim"]);
    a.set_ellipsize(gtk::pango::EllipsizeMode::End);
    a.set_max_width_chars(36);
    card.pack_start(&a, false, false, 0);
    let mut meta = vec![];
    if let Some(v) = it.views {
        meta.push(format!("{} views", fmt_count(v)));
    }
    if let Some(p) = it.published {
        meta.push(fmt_ago(p));
    }
    card.pack_start(&label(&meta.join(" · "), &["mt-dim"]), false, false, 0);
    let btns = hbox(6);
    match &have {
        Some(id) => {
            let b = icon_button("media-playback-start-symbolic", "Watch", "mt-primary");
            let (app2, id) = (app.clone(), id.clone());
            b.connect_clicked(move |_| app2.play(&id, Some(Queue { label: "Feeds".into(), ids: vec![id.clone()] })));
            btns.pack_start(&b, false, false, 0);
        }
        None => {
            let b = icon_button("folder-download-symbolic", "Download", "mt-primary");
            let app2 = app.clone();
            let url = it.youtube_url.clone().unwrap_or_else(|| it.link.clone());
            b.connect_clicked(move |_| super::dl::open_download_dialog(&app2, Some(url.clone()), None));
            btns.pack_start(&b, false, false, 0);
        }
    }
    if !it.link.is_empty() {
        let host = url::Url::parse(&it.link).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())).unwrap_or_else(|| "site".into());
        let b = icon_button("web-browser-symbolic", &format!("Open on {host}"), "mt-pill");
        let link = it.link.clone();
        b.connect_clicked(move |_| open_external(&link));
        btns.pack_start(&b, false, false, 0);
    }
    if let Some(y) = it.youtube_url.as_ref().filter(|y| !it.link.contains("youtube.com") && *y != &it.link) {
        let b = icon_button("web-browser-symbolic", "YouTube", "mt-pill");
        let y = y.clone();
        b.connect_clicked(move |_| open_external(&y));
        btns.pack_start(&b, false, false, 0);
    }
    card.pack_start(&btns, false, false, 2);
    let c = gtk::EventBox::new();
    c.add(&card);
    add_class(&c, "mt-card");
    c.upcast()
}

pub fn feeds(app: &Rc<App>) {
    let actions = page_header(
        &app.content,
        "Feeds",
        "Follow YouTube channels and playlists, or Invidious feeds (including your private subscriptions feed). New videos show up here; download them or open them online.",
    );
    let refresh = icon_button("view-refresh-symbolic", "Refresh all", "mt-pill");
    {
        let app = app.clone();
        refresh.connect_clicked(move |_| app.core.feeds.refresh_in_background(None));
    }
    actions.pack_start(&refresh, false, false, 0);

    // add a feed
    let add_row = hbox(8);
    let url = gtk::Entry::new();
    url.set_placeholder_text(Some("Paste a channel / playlist link, a YouTube or Invidious RSS feed, or your Invidious subscriptions feed"));
    url.set_hexpand(true);
    let name = gtk::Entry::new();
    name.set_placeholder_text(Some("Name (optional)"));
    name.set_width_chars(18);
    let add = icon_button("list-add-symbolic", "Add feed", "mt-primary");
    add_row.pack_start(&url, true, true, 0);
    add_row.pack_start(&name, false, false, 0);
    add_row.pack_start(&add, false, false, 0);
    app.content.pack_start(&add_row, false, false, 0);
    let add_status = label("", &[]);
    add_status.set_line_wrap(true);
    add_status.set_no_show_all(true);
    app.content.pack_start(&add_status, false, false, 0);
    let do_add = {
        let (app, url, name, add, add_status) = (app.clone(), url.clone(), name.clone(), add.clone(), add_status.clone());
        move || {
            let u = url.text().trim().to_string();
            if u.is_empty() {
                return;
            }
            let n = name.text().trim().to_string();
            add.set_sensitive(false);
            add_status.set_text("Looking up the feed…");
            add_status.show();
            let feeds = app.core.feeds.clone();
            let (app2, url2, name2, add2, st2) = (app.clone(), url.clone(), name.clone(), add.clone(), add_status.clone());
            bg(move || feeds.add(&u, &n), move |res| {
                add2.set_sensitive(true);
                match res {
                    Ok(f) => {
                        url2.set_text("");
                        name2.set_text("");
                        st2.hide();
                        app2.feed_filter.borrow_mut().feed = Some(f.id.clone());
                        app2.toast(&format!("Added “{}” — {} videos", f.display_name(), f.items.len()));
                    }
                    Err(e) => st2.set_markup(&format!("<b>{}</b>  {}", gtk::glib::markup_escape_text(&e.title), gtk::glib::markup_escape_text(&e.hint))),
                }
            });
        }
    };
    let do_add = Rc::new(do_add);
    {
        let d = do_add.clone();
        add.connect_clicked(move |_| d());
    }
    {
        let d = do_add.clone();
        url.connect_activate(move |_| d());
    }

    // filters
    let filters = hbox(10);
    let which = gtk::ComboBoxText::new();
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some("Filter videos…"));
    search.set_text(&app.feed_filter.borrow().query);
    let hide_have = gtk::CheckButton::with_label("Hide ones I already have");
    hide_have.set_active(app.feed_filter.borrow().hide_have);
    let hide_shorts = gtk::CheckButton::with_label("Hide Shorts");
    hide_shorts.set_active(app.feed_filter.borrow().hide_shorts);
    filters.pack_start(&which, false, false, 0);
    filters.pack_start(&search, false, false, 0);
    filters.pack_start(&hide_have, false, false, 0);
    filters.pack_start(&hide_shorts, false, false, 0);
    app.content.pack_start(&filters, false, false, 0);

    let body = vbox(14);
    app.content.pack_start(&body, false, false, 0);

    let rebuilding = Rc::new(std::cell::Cell::new(false));
    let rebuild: Rc<dyn Fn(&Rc<App>)> = {
        let (body, which, rb) = (body.clone(), which.clone(), rebuilding.clone());
        Rc::new(move |app: &Rc<App>| render_body(app, &body, &which, &rb))
    };
    {
        let (app2, r, rb) = (app.clone(), rebuild.clone(), rebuilding.clone());
        which.connect_changed(move |c| {
            if rb.get() {
                return;
            }
            let id = c.active_id().map(|s| s.to_string()).filter(|s| !s.is_empty());
            if app2.feed_filter.borrow().feed != id {
                app2.feed_filter.borrow_mut().feed = id;
                r(&app2);
            }
        });
    }
    {
        let (app2, r) = (app.clone(), rebuild.clone());
        search.connect_search_changed(move |s| {
            app2.feed_filter.borrow_mut().query = s.text().to_string();
            r(&app2);
        });
    }
    {
        let (app2, r) = (app.clone(), rebuild.clone());
        hide_have.connect_toggled(move |c| {
            app2.feed_filter.borrow_mut().hide_have = c.is_active();
            r(&app2);
        });
    }
    {
        let (app2, r) = (app.clone(), rebuild.clone());
        hide_shorts.connect_toggled(move |c| {
            app2.feed_filter.borrow_mut().hide_shorts = c.is_active();
            r(&app2);
        });
    }
    rebuild(app);
    // live: re-render when feeds change (refresh finished, feed added)
    let seen = Rc::new(std::cell::Cell::new(app.core.feeds.generation.load(Ordering::Relaxed)));
    let r = rebuild.clone();
    *app.live.borrow_mut() = Some(Box::new(move |app: &Rc<App>| {
        let g = app.core.feeds.generation.load(Ordering::Relaxed);
        if g != seen.get() {
            seen.set(g);
            r(app);
        }
    }));
}

fn render_body(app: &Rc<App>, body: &gtk::Box, which: &gtk::ComboBoxText, rebuilding: &std::cell::Cell<bool>) {
    clear(body);
    app.thumbs.clear_queue();
    let feeds: Vec<Feed> = app.core.feeds.store.read(|s| s.feeds.clone());
    let filter_feed = app.feed_filter.borrow().feed.clone().filter(|f| feeds.iter().any(|x| &x.id == f));
    // feed chooser
    rebuilding.set(true);
    which.remove_all();
    which.append(Some(""), &format!("All feeds ({})", feeds.len()));
    for f in &feeds {
        let mark = if f.error.is_some() { "⚠ " } else { "" };
        which.append(Some(&f.id), &format!("{mark}{} ({})", f.display_name(), f.items.len()));
    }
    which.set_active_id(Some(filter_feed.as_deref().unwrap_or("")));
    rebuilding.set(false);

    if feeds.is_empty() {
        empty_state(
            body,
            "No feeds yet",
            "Paste a YouTube channel link (like https://www.youtube.com/@name), a playlist link, or an RSS feed. For Invidious, use your “Subscriptions RSS” link from Invidious → Preferences — the token in it is kept private on this computer and hidden on screen.",
        );
        body.show_all();
        return;
    }

    // info + errors for the chosen feed (or errors of all feeds)
    let shown: Vec<&Feed> = feeds.iter().filter(|f| filter_feed.as_ref().map(|x| *x == f.id).unwrap_or(true)).collect();
    if let Some(f) = filter_feed.as_ref().and_then(|id| feeds.iter().find(|x| &x.id == id)) {
        let panel = hbox(10);
        add_class(&panel, "mt-panel");
        let text = vbox(2);
        text.pack_start(&label(&f.display_name(), &["mt-h2"]), false, false, 0);
        let u = label(&mask_secrets(&f.url), &["mt-dim"]);
        u.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        text.pack_start(&u, false, false, 0);
        let refreshing = app.core.feeds.is_refreshing(Some(&f.id));
        text.pack_start(
            &label(&if refreshing { "Refreshing…".to_string() } else { format!("{} videos · checked {}", f.items.len(), f.last_fetch.map(fmt_ago).unwrap_or_else(|| "never".into())) }, &["mt-dim"]),
            false,
            false,
            0,
        );
        panel.pack_start(&text, true, true, 0);
        let btns = hbox(6);
        btns.set_valign(gtk::Align::Center);
        let rb = button("Refresh", "mt-pill");
        {
            let (app2, id) = (app.clone(), f.id.clone());
            rb.connect_clicked(move |_| app2.core.feeds.refresh_in_background(Some(id.clone())));
        }
        let ren = button("Rename", "mt-pill");
        {
            let (app2, id, n) = (app.clone(), f.id.clone(), f.display_name());
            ren.connect_clicked(move |_| {
                if let Some(nn) = ask_text(&app2, "Rename feed", "", &n, "_Save") {
                    app2.core.feeds.rename(&id, &nn);
                }
            });
        }
        let rm = button("Remove", "mt-pill");
        {
            let (app2, id, n) = (app.clone(), f.id.clone(), f.display_name());
            rm.connect_clicked(move |_| {
                if confirm(&app2, &format!("Remove the feed “{n}”?"), "Downloaded videos stay in your library.", "_Remove") {
                    app2.feed_filter.borrow_mut().feed = None;
                    app2.core.feeds.remove(&id);
                }
            });
        }
        btns.pack_start(&rb, false, false, 0);
        btns.pack_start(&ren, false, false, 0);
        btns.pack_start(&rm, false, false, 0);
        panel.pack_end(&btns, false, false, 0);
        body.pack_start(&panel, false, false, 0);
    }
    for f in &shown {
        if let Some(e) = &f.error {
            let (eb, acts) = error_box(&format!("{}: {}", f.display_name(), e.title), &e.hint);
            let rb = button("Try again", "mt-pill");
            let (app2, id) = (app.clone(), f.id.clone());
            rb.connect_clicked(move |_| app2.core.feeds.refresh_in_background(Some(id.clone())));
            acts.pack_start(&rb, false, false, 0);
            if !f.items.is_empty() {
                acts.pack_start(&label("Showing the videos from the last time it worked.", &["mt-dim"]), false, false, 0);
            }
            body.pack_start(&eb, false, false, 0);
        }
    }

    // items
    let flt = app.feed_filter.borrow();
    let have = have_map(app);
    let q = flt.query.to_lowercase();
    let mut seen = HashSet::new();
    let mut items: Vec<FeedItem> = shown.iter().flat_map(|f| f.items.iter().cloned()).collect();
    items.sort_by(|a, b| b.published.unwrap_or(0.0).total_cmp(&a.published.unwrap_or(0.0)));
    let total = items.len();
    items.retain(|i| seen.insert(i.key.clone()));
    items.retain(|i| !(flt.hide_shorts && i.short));
    items.retain(|i| !(flt.hide_have && i.video_id.as_ref().map(|v| have.contains_key(v)).unwrap_or(false)));
    items.retain(|i| q.is_empty() || i.title.to_lowercase().contains(&q) || i.author.to_lowercase().contains(&q));
    drop(flt);
    let hidden = total - items.len();
    if hidden > 0 {
        body.pack_start(&label(&format!("{} videos · {hidden} hidden by the filters", items.len()), &["mt-dim"]), false, false, 0);
    }
    if items.is_empty() {
        body.pack_start(&para("Nothing to show with these filters.", &["mt-dim"]), false, false, 0);
        body.show_all();
        return;
    }
    let fb = flowbox();
    body.pack_start(&fb, false, false, 0);
    let more = button("", "mt-pill");
    more.set_halign(gtk::Align::Center);
    more.set_no_show_all(true);
    body.pack_start(&more, false, false, 0);
    let items = Rc::new(items);
    let shown_n = Rc::new(std::cell::Cell::new(0usize));
    let add_page = {
        let (app, fb, more, items, shown_n) = (app.clone(), fb.clone(), more.clone(), items.clone(), shown_n.clone());
        Rc::new(move || {
            let start = shown_n.get();
            let end = (start + 48).min(items.len());
            for it in &items[start..end] {
                fb.insert(&feed_card(&app, it), -1);
            }
            shown_n.set(end);
            more.set_label(&format!("Show more ({} left)", items.len() - end));
            more.set_visible(end < items.len());
            fb.show_all();
        })
    };
    add_page();
    {
        let a = add_page.clone();
        more.connect_clicked(move |_| a());
    }
    body.show_all();
}

