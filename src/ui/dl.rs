//! The Download dialog and the Downloads page.

use super::widgets::*;
use super::{App, Route};
use crate::downloads::{self, Job, NewJob, BROWSERS, QUALITIES};
use crate::util::*;
use gtk::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

fn setting(app: &App, key: &str) -> Option<String> {
    let path = app.core.data_dir.join("settings.json");
    let v: serde_json::Value = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    v.get(key).and_then(|x| x.as_str()).map(String::from)
}

fn set_setting(app: &App, key: &str, val: &str) {
    let path = app.core.data_dir.join("settings.json");
    let mut v: serde_json::Value = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(serde_json::json!({}));
    if !v.is_object() {
        v = serde_json::json!({});
    }
    v[key] = serde_json::Value::String(val.to_string());
    let _ = std::fs::write(path, serde_json::to_vec_pretty(&v).unwrap_or_default());
}

/// Where playlists / channels go by default: an existing playlist_dl / channel_dl folder.
fn convention_folder(app: &App, kind: &str) -> Option<String> {
    let names: &[&str] = match kind {
        "playlist" => &["playlist_dl", "playlists", "playlist"],
        "channel" => &["channel_dl", "channels", "channel"],
        _ => return None,
    };
    let d = app.core.lib.read();
    for l in &d.libs {
        for c in d.children(&l.id) {
            if names.contains(&c.name.to_lowercase().as_str()) {
                return Some(c.key.clone());
            }
        }
    }
    None
}

fn kind_text(kind: &str) -> &'static str {
    match kind {
        "playlist" => "Playlist — every video in it is downloaded.",
        "channel" => "Channel — all of its uploads are downloaded. That can be a lot!",
        "video_in_playlist" => "A video that's part of a playlist.",
        _ => "Single video.",
    }
}

pub fn open_download_dialog(app: &Rc<App>, url: Option<String>, folder: Option<String>) {
    if app.core.lib.read().libs.is_empty() {
        message(app, "Add a library first", "Downloads are saved into one of your library folders. Add one on the Libraries page.", false);
        app.go(Route::Libraries);
        return;
    }
    let d = gtk::Dialog::with_buttons(
        Some("Download"),
        Some(&app.window),
        gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
        &[("_Cancel", gtk::ResponseType::Cancel), ("_Download", gtk::ResponseType::Ok)],
    );
    d.set_default_size(640, 760);
    d.set_default_response(gtk::ResponseType::Ok);
    let area = d.content_area();
    area.set_spacing(8);
    area.set_margin_top(12);
    area.set_margin_bottom(12);
    area.set_margin_start(16);
    area.set_margin_end(16);

    area.pack_start(&label("Video, playlist or channel link", &["mt-title"]), false, false, 0);
    let entry = gtk::Entry::new();
    entry.set_placeholder_text(Some("https://www.youtube.com/watch?v=…"));
    entry.set_activates_default(true);
    let initial = url.or_else(|| {
        gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD)
            .wait_for_text()
            .map(|t| t.trim().to_string())
            .filter(|t| t.starts_with("http") && !t.contains(char::is_whitespace))
    });
    if let Some(u) = &initial {
        entry.set_text(u);
    }
    area.pack_start(&entry, false, false, 0);
    let kind_label = label("", &["mt-dim"]);
    area.pack_start(&kind_label, false, false, 0);
    let whole = gtk::CheckButton::with_label("Download the whole playlist instead of just this video");
    whole.set_no_show_all(true);
    area.pack_start(&whole, false, false, 0);

    area.pack_start(&label("Save into", &["mt-title"]), false, false, 4);
    let pre = folder.clone().or_else(|| app.last_folder.borrow().clone()).or_else(|| app.core.lib.read().libs.first().map(|l| l.id.clone()));
    let (list, chosen, lb) = folder_list(app, pre.as_deref());
    area.pack_start(&list, true, true, 0);
    let subfolder = gtk::CheckButton::with_label("Put it in its own sub-folder (named after the playlist / channel)");
    area.pack_start(&subfolder, false, false, 0);

    let grid = gtk::Grid::new();
    grid.set_column_spacing(10);
    grid.set_row_spacing(6);
    let quality = gtk::ComboBoxText::new();
    for (id, l, _) in QUALITIES {
        quality.append(Some(id), l);
    }
    quality.set_active_id(Some(&setting(app, "quality").unwrap_or_else(|| "best".into())));
    if quality.active_id().is_none() {
        quality.set_active_id(Some("best"));
    }
    grid.attach(&label("Quality", &[]), 0, 0, 1, 1);
    grid.attach(&quality, 1, 0, 1, 1);
    let cookies = gtk::ComboBoxText::new();
    cookies.append(Some(""), "Don't use cookies");
    for b in BROWSERS {
        cookies.append(Some(b), &format!("Use my {} login", b[..1].to_uppercase() + &b[1..]));
    }
    cookies.set_active_id(Some(&setting(app, "cookies").unwrap_or_default()));
    grid.attach(&label("If downloads fail", &[]), 0, 1, 1, 1);
    grid.attach(&cookies, 1, 1, 1, 1);
    area.pack_start(&grid, false, false, 4);
    area.pack_start(
        &para("Cookies help when YouTube says “confirm you're not a bot” or for age-restricted videos: yt-dlp reads your YouTube login from that browser. Close the browser first if it fails.", &["mt-dim"]),
        false,
        false,
        0,
    );
    let subs = gtk::CheckButton::with_label("Download English subtitles");
    subs.set_active(setting(app, "subs").as_deref() != Some("0"));
    let sidecars = gtk::CheckButton::with_label("Save thumbnail and info (title, channel, description) next to the video");
    sidecars.set_active(true);
    area.pack_start(&subs, false, false, 0);
    area.pack_start(&sidecars, false, false, 0);

    let yt = hbox(8);
    let yt_label = label("Checking yt-dlp…", &["mt-dim"]);
    let upd = button("Update yt-dlp", "mt-pill");
    upd.set_no_show_all(true);
    yt.pack_start(&yt_label, false, false, 0);
    yt.pack_end(&upd, false, false, 0);
    area.pack_start(&yt, false, false, 4);
    let err_label = label("", &["mt-title"]);
    err_label.set_line_wrap(true);
    err_label.set_no_show_all(true);
    area.pack_start(&err_label, false, false, 0);

    // yt-dlp status (runs a subprocess, so off the UI thread)
    {
        let (yt_label, upd) = (yt_label.clone(), upd.clone());
        bg(downloads::ytdlp_info, move |info| {
            if !info.installed {
                yt_label.set_text("yt-dlp isn't installed. Install it with:  pipx install \"yt-dlp[default]\"");
                return;
            }
            let age = info.age_days.map(|a| format!(" ({a} days old)")).unwrap_or_default();
            yt_label.set_text(&format!("yt-dlp {}{age}{}", info.version.unwrap_or_default(), if which("ffmpeg").is_none() { " · ffmpeg missing (lower quality)" } else { "" }));
            if info.age_days.unwrap_or(0) > 30 {
                yt_label.set_text(&format!("{} — older versions often break on YouTube", yt_label.text()));
            }
            upd.show();
        });
    }
    {
        let app2 = app.clone();
        let yt_label = yt_label.clone();
        upd.connect_clicked(move |b| {
            b.set_sensitive(false);
            yt_label.set_text("Updating yt-dlp…");
            let (app3, b2, yl) = (app2.clone(), b.clone(), yt_label.clone());
            bg(downloads::update_ytdlp, move |(ok, out)| {
                b2.set_sensitive(true);
                yl.set_text(if ok { "yt-dlp updated." } else { "Update didn't work — see the details." });
                show_text(&app3, if ok { "yt-dlp updated" } else { "yt-dlp update failed" }, &out);
            });
        });
    }

    // react to the link
    let kind = Rc::new(RefCell::new(String::from("video")));
    let user_picked = Rc::new(std::cell::Cell::new(folder.is_some()));
    {
        let ul = user_picked.clone();
        lb.connect_button_press_event(move |_, _| {
            ul.set(true);
            gtk::glib::Propagation::Proceed
        });
    }
    let update = {
        let (app, entry, kind_label, whole, subfolder, kind, lb, ul) = (app.clone(), entry.clone(), kind_label.clone(), whole.clone(), subfolder.clone(), kind.clone(), lb.clone(), user_picked.clone());
        Rc::new(move || {
            let u = entry.text().trim().to_string();
            if u.is_empty() {
                kind_label.set_text("Paste a link from YouTube (or any site yt-dlp supports).");
                whole.hide();
                return;
            }
            if !downloads::valid_url(&u) {
                kind_label.set_text("That doesn't look like a link yet — it should start with https://");
                whole.hide();
                return;
            }
            let raw = downloads::detect_kind(&u);
            whole.set_visible(raw == "video_in_playlist");
            let k: String = match raw {
                "video_in_playlist" if whole.is_active() => "playlist".into(),
                "video_in_playlist" => "video".into(),
                other => other.into(),
            };
            kind_label.set_text(kind_text(if raw == "video_in_playlist" && !whole.is_active() { raw } else { &k }));
            if *kind.borrow() != k {
                subfolder.set_active(k != "video");
                if !ul.get() {
                    if let Some(f) = convention_folder(&app, &k) {
                        select_folder_row(&app, &lb, &f);
                    }
                }
            }
            *kind.borrow_mut() = k;
        })
    };
    {
        let u = update.clone();
        entry.connect_changed(move |_| u());
    }
    {
        let u = update.clone();
        whole.connect_toggled(move |_| u());
    }
    *kind.borrow_mut() = String::new();
    update();

    d.show_all();
    loop {
        let r = d.run();
        if r != gtk::ResponseType::Ok {
            break;
        }
        let Some(folder) = chosen.borrow().clone() else {
            err_label.set_text("Pick a folder to save into.");
            err_label.show();
            continue;
        };
        let q = quality.active_id().map(|s| s.to_string()).unwrap_or_else(|| "best".into());
        let c = cookies.active_id().map(|s| s.to_string()).unwrap_or_default();
        set_setting(app, "quality", &q);
        set_setting(app, "cookies", &c);
        set_setting(app, "subs", if subs.is_active() { "1" } else { "0" });
        let res = app.core.downloads.add(NewJob {
            url: entry.text().trim().to_string(),
            mode: kind.borrow().clone(),
            folder: folder.clone(),
            subfolder: subfolder.is_active(),
            quality: q,
            subs: subs.is_active(),
            sidecars: sidecars.is_active(),
            cookies: if c.is_empty() { None } else { Some(c) },
        });
        match res {
            Ok(_) => {
                *app.last_folder.borrow_mut() = Some(folder);
                app.toast("Added to downloads");
                break;
            }
            Err(e) => {
                err_label.set_text(&e);
                err_label.show();
            }
        }
    }
    close(&d);
}

fn select_folder_row(_app: &App, lb: &gtk::ListBox, key: &str) {
    for row in lb.children() {
        if let Ok(row) = row.downcast::<gtk::ListBoxRow>() {
            if row.widget_name() == key {
                lb.select_row(Some(&row));
                return;
            }
        }
    }
}

// ---- downloads page ------------------------------------------------------------------------------

struct JobWidgets {
    bar: gtk::ProgressBar,
    status: gtk::Label,
}

fn status_text(app: &App, j: &Job) -> String {
    let items = match (j.item, j.items) {
        (Some(a), Some(b)) => format!(" · video {a} of {b}"),
        _ => String::new(),
    };
    match j.status.as_str() {
        "running" => {
            let mut s = format!("Downloading {:.0}%", j.percent);
            if let Some(sp) = &j.speed {
                s += &format!(" · {sp}");
            }
            if let Some(e) = &j.eta {
                s += &format!(" · {e} left");
            }
            s + &items
        }
        "queued" => "Waiting in line".into(),
        "waiting" => {
            let left = j.wait_until.map(|t| (t - now()).max(0.0)).unwrap_or(0.0);
            format!("Trying again in {left:.0}s (attempt {} of 4)", j.attempt + 1)
        }
        "done" => format!("Done{} · saved in {}", j.warning.as_ref().map(|w| format!(" (warning: {w})")).unwrap_or_default(), app.core.path_label(&app.core.downloads.folder_of(j))),
        "partial" => format!("Partly done — {} saved, {} failed", j.files.len(), j.item_errors.len()),
        "failed" => "Failed".into(),
        "cancelled" => "Cancelled".into(),
        "interrupted" => "Interrupted".into(),
        s => s.to_string(),
    }
}

fn signature(jobs: &[Job]) -> String {
    jobs.iter().map(|j| format!("{}:{}:{}:{}:{}", j.id, j.status, j.error.as_ref().map(|e| e.code.as_str()).unwrap_or(""), j.item_errors.len(), j.files.len())).collect::<Vec<_>>().join("|")
}

pub fn downloads_page(app: &Rc<App>) {
    let actions = page_header(&app.content, "Downloads", "One download runs at a time. Failed downloads are explained and retried automatically when retrying can help.");
    let newb = icon_button("list-add-symbolic", "New download", "mt-primary");
    {
        let app = app.clone();
        newb.connect_clicked(move |_| open_download_dialog(&app, None, None));
    }
    let clear_b = button("Clear finished", "mt-pill");
    {
        let app = app.clone();
        clear_b.connect_clicked(move |_| {
            app.core.downloads.clear_finished();
            app.render();
        });
    }
    let upd = button("Update yt-dlp", "mt-pill");
    {
        let app = app.clone();
        upd.connect_clicked(move |b| {
            b.set_sensitive(false);
            let (app2, b2) = (app.clone(), b.clone());
            app.toast("Updating yt-dlp…");
            bg(downloads::update_ytdlp, move |(ok, out)| {
                b2.set_sensitive(true);
                show_text(&app2, if ok { "yt-dlp updated" } else { "yt-dlp update failed" }, &out);
            });
        });
    }
    actions.pack_start(&upd, false, false, 0);
    actions.pack_start(&clear_b, false, false, 0);
    actions.pack_start(&newb, false, false, 0);

    let list = vbox(10);
    app.content.pack_start(&list, false, false, 0);
    let widgets: Rc<RefCell<HashMap<String, JobWidgets>>> = Rc::new(RefCell::new(HashMap::new()));
    let sig = Rc::new(RefCell::new(String::new()));
    let build = {
        let (list, widgets, sig) = (list.clone(), widgets.clone(), sig.clone());
        move |app: &Rc<App>| {
            let mut jobs = app.core.downloads.jobs();
            jobs.reverse();
            let s = signature(&jobs);
            if *sig.borrow() == s {
                let w = widgets.borrow();
                for j in &jobs {
                    if let Some(jw) = w.get(&j.id) {
                        jw.bar.set_fraction(j.percent / 100.0);
                        jw.status.set_text(&status_text(app, j));
                    }
                }
                return;
            }
            *sig.borrow_mut() = s;
            clear(&list);
            widgets.borrow_mut().clear();
            if jobs.is_empty() {
                let a = empty_state(&list, "No downloads yet", "Paste a YouTube link with the Download button (or Ctrl+V anywhere).");
                let b = button("Download something", "mt-primary");
                let app2 = app.clone();
                b.connect_clicked(move |_| open_download_dialog(&app2, None, None));
                a.pack_start(&b, false, false, 0);
            }
            for j in &jobs {
                let (w, jw) = job_card(app, j);
                list.pack_start(&w, false, false, 0);
                widgets.borrow_mut().insert(j.id.clone(), jw);
            }
            list.show_all();
        }
    };
    build(app);
    *app.live.borrow_mut() = Some(Box::new(build));
}

fn job_card(app: &Rc<App>, j: &Job) -> (gtk::Box, JobWidgets) {
    let core = &app.core;
    let card = vbox(6);
    add_class(&card, "mt-panel");
    let top = hbox(10);
    let icon = match j.status.as_str() {
        "done" => "object-select-symbolic",
        "failed" => "dialog-error-symbolic",
        "partial" | "interrupted" | "waiting" => "dialog-warning-symbolic",
        "cancelled" => "process-stop-symbolic",
        _ => "folder-download-symbolic",
    };
    top.pack_start(&gtk::Image::from_icon_name(Some(icon), gtk::IconSize::LargeToolbar), false, false, 0);
    let text = vbox(2);
    let title = j.title.clone().unwrap_or_else(|| j.url.clone());
    let t = label(&title, &["mt-title"]);
    t.set_ellipsize(gtk::pango::EllipsizeMode::End);
    text.pack_start(&t, false, false, 0);
    let kind = match j.mode.as_str() {
        "playlist" => "Playlist",
        "channel" => "Channel",
        _ => "Video",
    };
    let q = QUALITIES.iter().find(|q| q.0 == j.quality).map(|q| q.1).unwrap_or("Best");
    let sub = label(&format!("{kind} · {q} · into {} · {}", core.path_label(&j.folder), fmt_ago(j.created)), &["mt-dim"]);
    sub.set_ellipsize(gtk::pango::EllipsizeMode::End);
    text.pack_start(&sub, false, false, 0);
    let status = label(&status_text(app, j), &[]);
    status.set_ellipsize(gtk::pango::EllipsizeMode::End);
    text.pack_start(&status, false, false, 0);
    top.pack_start(&text, true, true, 0);

    let btns = hbox(6);
    btns.set_valign(gtk::Align::Center);
    let add_btn = |text: &str, class: &str| {
        let b = button(text, class);
        btns.pack_start(&b, false, false, 0);
        b
    };
    let id = j.id.clone();
    if j.is_active() {
        let b = add_btn("Cancel", "mt-pill");
        let (app2, id) = (app.clone(), id.clone());
        b.connect_clicked(move |_| app2.core.downloads.cancel(&id));
    }
    if matches!(j.status.as_str(), "done" | "partial") {
        let ids: Vec<String> = {
            let d = core.lib.read();
            j.files.iter().filter_map(|f| d.videos.values().find(|v| v.path.to_string_lossy() == f.as_str()).map(|v| v.id.clone())).collect()
        };
        if let Some(first) = ids.first().cloned() {
            let b = add_btn("Watch", "mt-primary");
            let (app2, ids) = (app.clone(), ids.clone());
            let label_text = title.clone();
            b.connect_clicked(move |_| app2.play(&first, Some(super::Queue { label: label_text.clone(), ids: ids.clone() })));
        }
        let folder = core.downloads.folder_of(j);
        let b = add_btn("Show folder", "mt-pill");
        let app2 = app.clone();
        b.connect_clicked(move |_| app2.go(Route::Folder(folder.clone())));
    }
    if matches!(j.status.as_str(), "failed" | "cancelled" | "interrupted" | "partial") {
        if j.status == "partial" && j.item_errors.iter().any(|e| !e.permanent) {
            let b = add_btn("Retry failed items", "mt-pill");
            let (app2, id) = (app.clone(), id.clone());
            b.connect_clicked(move |_| {
                if let Err(e) = app2.core.downloads.retry(&id, true) {
                    message(&app2, "Couldn't retry", &e, true);
                }
            });
        }
        let b = add_btn(if j.status == "partial" { "Retry all" } else { "Retry" }, if j.status == "partial" { "mt-pill" } else { "mt-primary" });
        let (app2, id) = (app.clone(), id.clone());
        b.connect_clicked(move |_| {
            if let Err(e) = app2.core.downloads.retry(&id, false) {
                message(&app2, "Couldn't retry", &e, true);
            }
        });
    }
    {
        let b = add_btn("Log", "mt-pill");
        let (app2, id) = (app.clone(), id.clone());
        b.connect_clicked(move |_| {
            let log = app2.core.downloads.jobs().into_iter().find(|x| x.id == id).map(|x| x.log.join("\n")).unwrap_or_default();
            show_text(&app2, "Download log", if log.is_empty() { "(nothing yet)" } else { &log });
        });
    }
    if !j.is_active() {
        let b = icon_button("window-close-symbolic", "", "mt-flat");
        b.set_tooltip_text(Some("Remove from this list (files stay)"));
        let (app2, id) = (app.clone(), id.clone());
        b.connect_clicked(move |_| {
            app2.core.downloads.remove(&id);
        });
        btns.pack_start(&b, false, false, 0);
    }
    top.pack_end(&btns, false, false, 0);
    card.pack_start(&top, false, false, 0);

    let bar = gtk::ProgressBar::new();
    add_class(&bar, "mt-dlbar");
    bar.set_fraction(j.percent / 100.0);
    bar.set_no_show_all(true);
    bar.set_visible(matches!(j.status.as_str(), "running" | "waiting" | "queued"));
    card.pack_start(&bar, false, false, 0);

    if let Some(e) = j.error.as_ref().filter(|_| !matches!(j.status.as_str(), "queued" | "cancelled" | "running")) {
        let (eb, acts) = error_box(&e.title, &e.hint);
        if e.code == "outdated" || e.code == "unknown" {
            let b = button("Update yt-dlp", "mt-pill");
            let app2 = app.clone();
            b.connect_clicked(move |_| {
                let app3 = app2.clone();
                app2.toast("Updating yt-dlp…");
                bg(downloads::update_ytdlp, move |(ok, out)| show_text(&app3, if ok { "yt-dlp updated — press Retry" } else { "yt-dlp update failed" }, &out));
            });
            acts.pack_start(&b, false, false, 0);
        }
        if matches!(e.code.as_str(), "bot_check" | "age" | "members") && j.cookies.is_none() {
            acts.pack_start(&para("Tip: start the download again and choose your browser under “If downloads fail”.", &["mt-dim"]), false, false, 0);
        }
        if let Some(detail) = &e.detail {
            let exp = gtk::Expander::new(Some("What yt-dlp said"));
            let l = label(detail, &["mt-mono"]);
            l.set_line_wrap(true);
            l.set_line_wrap_mode(gtk::pango::WrapMode::Char);
            l.set_selectable(true);
            exp.add(&l);
            eb.pack_start(&exp, false, false, 0);
        }
        card.pack_start(&eb, false, false, 0);
    }
    if !j.item_errors.is_empty() {
        let exp = gtk::Expander::new(Some(&format!("{} videos in this playlist failed", j.item_errors.len())));
        let b = vbox(2);
        for ie in j.item_errors.iter().take(100) {
            let l = label(&format!("{} — {}{}", ie.id, ie.title, if ie.permanent { " (can't be retried)" } else { "" }), &["mt-dim"]);
            l.set_tooltip_text(Some(&ie.message));
            l.set_ellipsize(gtk::pango::EllipsizeMode::End);
            b.pack_start(&l, false, false, 0);
        }
        exp.add(&b);
        card.pack_start(&exp, false, false, 0);
    }
    (card, JobWidgets { bar, status })
}
