//! Library pages: home, videos, folders, channels, playlists, search, libraries, tidy up.

use super::cards::*;
use super::thumbs::Src;
use super::widgets::*;
use super::{App, Queue, Route};
use crate::library::{TidyFile, Video, ARCHIVE_DIR};
use crate::store::{unique_lib_id, LibConf, Playlist};
use crate::util::*;
use gtk::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

fn active_videos(app: &App) -> Vec<Arc<Video>> {
    app.core.lib.read().videos.values().filter(|v| !v.archived).cloned().collect()
}

fn select_button(app: &Rc<App>, actions: &gtk::Box) {
    let b = icon_button("object-select-symbolic", if app.select_mode.get() { "Selecting" } else { "Select" }, "mt-pill");
    let app = app.clone();
    b.connect_clicked(move |_| app.set_select_mode(!app.select_mode.get()));
    actions.pack_start(&b, false, false, 0);
}

fn play_buttons(app: &Rc<App>, actions: &gtk::Box, ids: Vec<String>, label_text: &str) {
    if ids.is_empty() {
        return;
    }
    let play = icon_button("media-playback-start-symbolic", "Play all", "mt-primary");
    let shuffle = icon_button("media-playlist-shuffle-symbolic", "Shuffle", "mt-pill");
    {
        let (app, ids, l) = (app.clone(), ids.clone(), label_text.to_string());
        play.connect_clicked(move |_| app.play(&ids[0], Some(Queue { label: l.clone(), ids: ids.clone() })));
    }
    {
        let (app, ids, l) = (app.clone(), ids, label_text.to_string());
        shuffle.connect_clicked(move |_| {
            let mut ids = ids.clone();
            shuffle_vec(&mut ids);
            let first = ids[0].clone();
            app.play(&first, Some(Queue { label: format!("{l} (shuffled)"), ids }));
        });
    }
    actions.pack_start(&play, false, false, 0);
    actions.pack_start(&shuffle, false, false, 0);
}

fn shuffle_vec<T>(v: &mut [T]) {
    let mut seed = (now() * 1e6) as u64 | 1;
    for i in (1..v.len()).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        v.swap(i, (seed % (i as u64 + 1)) as usize);
    }
}

fn no_library(app: &Rc<App>) -> bool {
    if !app.core.lib.read().libs.is_empty() {
        return false;
    }
    let actions = empty_state(
        &app.content,
        "Welcome to MeTube",
        "Add the folder where your downloaded YouTube videos live (for example /media/drive/YouTube). MeTube never changes your files unless you ask it to move or archive something.",
    );
    let add = icon_button("list-add-symbolic", "Add a library folder…", "mt-primary");
    let app2 = app.clone();
    add.connect_clicked(move |_| add_library(&app2));
    actions.pack_start(&add, false, false, 0);
    let imp = icon_button("document-open-symbolic", "Import from MeTube 1…", "mt-pill");
    let app3 = app.clone();
    imp.connect_clicked(move |_| import_v1(&app3));
    actions.pack_start(&imp, false, false, 0);
    true
}

// ---- home ------------------------------------------------------------------------------------

pub fn home(app: &Rc<App>) {
    if no_library(app) {
        return;
    }
    let core = &app.core;
    let vids = active_videos(app);
    if vids.is_empty() {
        let scanning = core.lib.scanning.load(std::sync::atomic::Ordering::Relaxed);
        empty_state(
            &app.content,
            if scanning { "Scanning your library…" } else { "No videos found yet" },
            if scanning { "The first scan of a big drive can take a minute." } else { "Check the folders on the Libraries page, or download something with the Download button." },
        );
        return;
    }
    let by_id: HashMap<String, Arc<Video>> = vids.iter().map(|v| (v.id.clone(), v.clone())).collect();
    let mut cont: Vec<(f64, Arc<Video>)> = core.state.read(|s| {
        s.progress
            .iter()
            .filter(|(_, p)| !p.watched && p.position > 10.0)
            .filter_map(|(id, p)| by_id.get(id).map(|v| (p.updated, v.clone())))
            .collect()
    });
    cont.sort_by(|a, b| b.0.total_cmp(&a.0));
    if !cont.is_empty() {
        section(&app.content, "Continue watching");
        video_grid(app, &app.content, cont.into_iter().take(8).map(|x| x.1).collect(), "Continue watching", true);
    }
    let mut recent = vids.clone();
    sort_videos(&mut recent, "added");
    let actions = section(&app.content, "Recently added");
    let all = button("See all", "mt-pill");
    let app2 = app.clone();
    all.connect_clicked(move |_| app2.go(Route::Videos));
    actions.pack_start(&all, false, false, 0);
    video_grid(app, &app.content, recent.into_iter().take(16).collect(), "Recently added", true);

    // newest feed items you don't have yet
    let items = super::feedpage::new_feed_items(app, 8);
    if !items.is_empty() {
        let actions = section(&app.content, "New in your feeds");
        let all = button("Open feeds", "mt-pill");
        let app2 = app.clone();
        all.connect_clicked(move |_| app2.go(Route::Feeds));
        actions.pack_start(&all, false, false, 0);
        let fb = flowbox();
        for it in items {
            fb.insert(&super::feedpage::feed_card(app, &it), -1);
        }
        app.content.pack_start(&fb, false, false, 0);
    }
}

// ---- all videos ------------------------------------------------------------------------------

pub fn videos(app: &Rc<App>) {
    if no_library(app) {
        return;
    }
    let mut vids = active_videos(app);
    let total = vids.len();
    if app.hide_watched.get() {
        let watched: std::collections::HashSet<String> = app.core.state.read(|s| s.progress.iter().filter(|(_, p)| p.watched).map(|(k, _)| k.clone()).collect());
        vids.retain(|v| !watched.contains(&v.id));
    }
    let size: u64 = vids.iter().map(|v| v.size).sum();
    let actions = page_header(&app.content, "All videos", &format!("{} of {total} videos · {}", vids.len(), fmt_size(size)));
    let sort = gtk::ComboBoxText::new();
    for (id, l) in [("added", "Newest added"), ("oldest", "Oldest added"), ("uploaded", "Upload date"), ("title", "Title A–Z"), ("longest", "Longest")] {
        sort.append(Some(id), l);
    }
    sort.set_active_id(Some(&app.sort.borrow()));
    {
        let app = app.clone();
        sort.connect_changed(move |c| {
            if let Some(id) = c.active_id() {
                *app.sort.borrow_mut() = id.to_string();
                app.render();
            }
        });
    }
    let hide = gtk::CheckButton::with_label("Hide watched");
    hide.set_active(app.hide_watched.get());
    {
        let app = app.clone();
        hide.connect_toggled(move |c| {
            app.hide_watched.set(c.is_active());
            app.render();
        });
    }
    actions.pack_start(&hide, false, false, 0);
    actions.pack_start(&sort, false, false, 0);
    select_button(app, &actions);
    sort_videos(&mut vids, &app.sort.borrow());
    video_grid(app, &app.content, vids, "All videos", true);
}

// ---- folders ---------------------------------------------------------------------------------

pub fn folders(app: &Rc<App>) {
    if no_library(app) {
        return;
    }
    let core = &app.core;
    page_header(&app.content, "Folders", "Your library folders. Give them friendly names and descriptions with Rename — the folders on disk keep their names.");
    let (libs, counts) = {
        let d = core.lib.read();
        let mut counts: HashMap<String, usize> = HashMap::new();
        for v in d.videos.values() {
            let mut k = v.folder.as_str();
            loop {
                *counts.entry(k.to_string()).or_default() += 1;
                match k.rfind('/') {
                    Some(i) => k = &k[..i],
                    None => break,
                }
            }
        }
        (d.libs.clone(), counts)
    };
    for l in libs {
        let actions = section(&app.content, &l.name);
        let open = icon_button("folder-open-symbolic", "Open", "mt-pill");
        let p = l.path.clone();
        open.connect_clicked(move |_| open_external(&p));
        actions.pack_start(&open, false, false, 0);
        if !std::path::Path::new(&l.path).is_dir() {
            let (b, _) = error_box("This folder isn't there", &format!("{} — is the drive unplugged?", l.path));
            app.content.pack_start(&b, false, false, 0);
            continue;
        }
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        let rows: Vec<(String, usize)> = {
            let d = core.lib.read();
            let mut out = vec![];
            fn walk(d: &crate::library::LibData, key: &str, depth: usize, out: &mut Vec<(String, usize)>) {
                for c in d.children(key) {
                    out.push((c.key.clone(), depth));
                    walk(d, &c.key, depth + 1, out);
                }
            }
            walk(&d, &l.id, 0, &mut out);
            out
        };
        let loose = counts.get(&l.id).copied().unwrap_or(0) - rows.iter().filter(|(_, d)| *d == 0).map(|(k, _)| counts.get(k).copied().unwrap_or(0)).sum::<usize>();
        let mut all_rows = vec![(l.id.clone(), usize::MAX)];
        all_rows.extend(rows);
        for (key, depth) in all_rows {
            let is_root = depth == usize::MAX;
            let n = if is_root { loose } else { counts.get(&key).copied().unwrap_or(0) };
            if is_root && n == 0 {
                continue;
            }
            let b = hbox(10);
            b.set_margin_start(if is_root { 0 } else { 22 * depth as i32 });
            let name = core.folder_label(&key);
            let archived = key.rsplit('/').next().map(|n| n.to_lowercase() == ARCHIVE_DIR).unwrap_or(false);
            b.pack_start(&gtk::Image::from_icon_name(Some(if archived { "folder-templates-symbolic" } else { "folder-symbolic" }), gtk::IconSize::LargeToolbar), false, false, 0);
            let text = vbox(1);
            text.pack_start(&label(if is_root { "Loose videos (not in a folder)" } else { &name }, &["mt-title"]), false, false, 0);
            let desc = core.folder_desc(&key);
            if !desc.is_empty() {
                let d = label(&desc, &["mt-dim"]);
                d.set_ellipsize(gtk::pango::EllipsizeMode::End);
                d.set_max_width_chars(90);
                text.pack_start(&d, false, false, 0);
            }
            b.pack_start(&text, true, true, 0);
            b.pack_end(&label(&format!("{n} video{}", if n == 1 { "" } else { "s" }), &["mt-dim"]), false, false, 8);
            let app2 = app.clone();
            let k2 = key.clone();
            let eb = clickable(&b, move || app2.go(Route::Folder(k2.clone())), None);
            add_class(&eb, "mt-row");
            let row = gtk::ListBoxRow::new();
            row.set_activatable(false);
            row.add(&eb);
            list.add(&row);
        }
        app.content.pack_start(&list, false, false, 0);
    }
}

pub fn folder(app: &Rc<App>, key: &str) {
    let core = &app.core;
    let (exists, path, is_lib, children) = {
        let d = core.lib.read();
        match d.folders.get(key) {
            Some(f) => (true, f.path.clone(), f.is_library, d.children(key).iter().map(|c| c.key.clone()).collect::<Vec<_>>()),
            None => (false, Default::default(), false, vec![]),
        }
    };
    if !exists {
        empty_state(&app.content, "Folder not found", "It may have been moved or renamed. Try Rescan.");
        return;
    }
    let title = core.path_label(key);
    let desc = core.folder_desc(key);
    let direct = core.lib.read().videos_in(key, false);
    let deep = app.deep_folder.get() || (direct.is_empty() && !children.is_empty());
    let mut vids = if deep { core.lib.read().videos_in(key, true) } else { direct.clone() };
    vids.retain(|v| !v.archived || key.contains(ARCHIVE_DIR));
    sort_videos(&mut vids, "playlist");
    if vids.iter().all(|v| v.playlist_index.is_none()) {
        sort_videos(&mut vids, "title");
    }
    let sub = format!(
        "{}{} videos · {}",
        if desc.is_empty() { String::new() } else { format!("{desc}\n") },
        vids.len(),
        fmt_size(vids.iter().map(|v| v.size).sum())
    );
    let actions = page_header(&app.content, &title, &sub);
    play_buttons(app, &actions, vids.iter().map(|v| v.id.clone()).collect(), &title);
    let more = icon_button("view-more-symbolic", "", "mt-pill");
    more.set_tooltip_text(Some("More"));
    {
        let (app, key, path) = (app.clone(), key.to_string(), path.clone());
        more.connect_clicked(move |b| {
            let m = gtk::Menu::new();
            if !is_lib {
                let (app, key) = (app.clone(), key.clone());
                menu_item(&m, "Rename / describe…", move || edit_folder(&app, &key));
            }
            {
                let (app, key) = (app.clone(), key.clone());
                menu_item(&m, "New sub-folder…", move || {
                    if let Some(n) = ask_text(&app, "New folder", &format!("Create a folder inside “{}”:", app.core.folder_label(&key)), "", "_Create") {
                        match app.core.lib.make_folder(&key, &n) {
                            Ok(k) => app.go(Route::Folder(k)),
                            Err(e) => message(&app, "Couldn't create the folder", &e, true),
                        }
                    }
                });
            }
            {
                let (app, key) = (app.clone(), key.clone());
                menu_item(&m, "Download into this folder…", move || super::dl::open_download_dialog(&app, None, Some(key.clone())));
            }
            let p = path.to_string_lossy().into_owned();
            menu_item(&m, "Open in file manager", move || open_external(&p));
            popup(&m, b);
        });
    }
    actions.pack_start(&more, false, false, 0);
    select_button(app, &actions);

    if !children.is_empty() {
        let fb = gtk::FlowBox::new();
        fb.set_selection_mode(gtk::SelectionMode::None);
        fb.set_max_children_per_line(10);
        fb.set_homogeneous(false);
        for c in &children {
            let n = core.lib.read().videos_in(c, true).len();
            let b = icon_button("folder-symbolic", &format!("{}  ·  {n}", core.folder_label(c)), "mt-chip");
            let (app2, c2) = (app.clone(), c.clone());
            b.connect_clicked(move |_| app2.go(Route::Folder(c2.clone())));
            fb.insert(&b, -1);
        }
        app.content.pack_start(&fb, false, false, 0);
        let incl = gtk::CheckButton::with_label("Include videos from sub-folders");
        incl.set_active(deep);
        incl.set_sensitive(!direct.is_empty());
        let app2 = app.clone();
        incl.connect_toggled(move |c| {
            app2.deep_folder.set(c.is_active());
            app2.render();
        });
        app.content.pack_start(&incl, false, false, 0);
    }
    if vids.is_empty() {
        empty_state(&app.content, "No videos here", "Use Download or Move to put videos in this folder.");
        return;
    }
    video_grid(app, &app.content, vids, &title, deep);
}

pub fn edit_folder(app: &Rc<App>, key: &str) {
    let core = &app.core;
    let cur = core.folder_meta.read(|m| m.get(key).cloned()).unwrap_or_default();
    let shown = core.folder_label(key);
    let real = key.rsplit('/').next().unwrap_or(key).to_string();
    let hint = format!("This only changes how MeTube shows it. The folder on disk stays “{real}”.");
    let Some((name, desc)) = ask_name_desc(app, "Rename folder", "Display name", if cur.name.is_empty() { &shown } else { &cur.name }, &cur.desc, "_Save", &hint) else { return };
    let name = if name == crate::pretty_folder(&real) || name == real { String::new() } else { name };
    core.folder_meta.update(|m| {
        if name.is_empty() && desc.is_empty() {
            m.remove(key);
        } else {
            m.insert(key.to_string(), crate::store::FolderMeta { name, desc });
        }
    });
    app.rerender_in_place();
}

// ---- channels --------------------------------------------------------------------------------

pub fn channels(app: &Rc<App>) {
    if no_library(app) {
        return;
    }
    let mut by: HashMap<String, (String, Vec<Arc<Video>>)> = HashMap::new();
    for v in active_videos(app) {
        if let (Some(k), Some(n)) = (&v.channel_key, &v.channel) {
            by.entry(k.clone()).or_insert_with(|| (n.clone(), vec![])).1.push(v.clone());
        }
    }
    let mut list: Vec<(String, String, Vec<Arc<Video>>)> = by.into_iter().map(|(k, (n, v))| (k, n, v)).collect();
    list.sort_by(|a, b| b.2.len().cmp(&a.2.len()).then(a.1.to_lowercase().cmp(&b.1.to_lowercase())));
    page_header(&app.content, "Channels", &format!("{} channels. Channel names come from each video's info file or channel_dl/<name>/ folders.", list.len()));
    if list.is_empty() {
        empty_state(&app.content, "No channel info yet", "Videos downloaded with an .info.json file show their channel. Tidy up → “Fetch missing info” can look it up for the others.");
        return;
    }
    let fb = flowbox();
    for (key, name, vids) in list {
        let card = vbox(6);
        card.set_size_request(THUMB_W, -1);
        let mut sorted = vids.clone();
        sort_videos(&mut sorted, "added");
        let (ov, _) = thumb_frame(app, Src::Video(sorted[0].clone()), THUMB_W, THUMB_H);
        let b = label(&format!("{} video{}", vids.len(), if vids.len() == 1 { "" } else { "s" }), &["mt-badge"]);
        b.set_halign(gtk::Align::End);
        b.set_valign(gtk::Align::End);
        ov.add_overlay(&b);
        card.pack_start(&ov, false, false, 0);
        card.pack_start(&wrap_label(&name, 1, 34, &["mt-card-title"]), false, false, 0);
        let size: u64 = vids.iter().map(|v| v.size).sum();
        card.pack_start(&label(&fmt_size(size), &["mt-dim"]), false, false, 0);
        let (app2, k2) = (app.clone(), key.clone());
        let eb = clickable(&card, move || app2.go(Route::Channel(k2.clone())), None);
        add_class(&eb, "mt-card");
        fb.insert(&eb, -1);
    }
    app.content.pack_start(&fb, false, false, 0);
}

pub fn channel(app: &Rc<App>, key: &str) {
    let mut vids: Vec<Arc<Video>> = active_videos(app).into_iter().filter(|v| v.channel_key.as_deref() == Some(key)).collect();
    sort_videos(&mut vids, "uploaded");
    let name = vids.first().and_then(|v| v.channel.clone()).unwrap_or_else(|| "Channel".into());
    let actions = page_header(&app.content, &name, &format!("{} videos · {}", vids.len(), fmt_size(vids.iter().map(|v| v.size).sum())));
    play_buttons(app, &actions, vids.iter().map(|v| v.id.clone()).collect(), &name);
    if let Some(u) = vids.iter().find_map(|v| v.channel_url.clone()) {
        let b = icon_button("web-browser-symbolic", "On YouTube", "mt-pill");
        b.connect_clicked(move |_| open_external(&u));
        actions.pack_start(&b, false, false, 0);
    }
    select_button(app, &actions);
    video_grid(app, &app.content, vids, &name, true);
}

// ---- playlists ---------------------------------------------------------------------------------

pub fn playlists(app: &Rc<App>) {
    let core = &app.core;
    let actions = page_header(&app.content, "Playlists", "Your playlists hold videos without moving any files. Playlists that came from playlist downloads are listed below.");
    let newb = icon_button("list-add-symbolic", "New playlist", "mt-primary");
    {
        let app = app.clone();
        newb.connect_clicked(move |_| {
            if let Some((name, desc)) = ask_name_desc(&app, "New playlist", "Name", "", "", "_Create", "Add videos with right-click → Save to playlist, or the Select button.") {
                if name.is_empty() {
                    return;
                }
                let id = new_id(10);
                let t = now();
                app.core.playlists.update(|p| p.playlists.push(Playlist { id: id.clone(), name, description: desc, items: vec![], created: t, updated: t }));
                app.refresh_sidebar();
                app.go(Route::UserPlaylist(id));
            }
        });
    }
    actions.pack_start(&newb, false, false, 0);
    let pls = core.playlists.read(|p| p.playlists.clone());
    let lib = core.lib.read();
    section(&app.content, "Your playlists");
    if pls.is_empty() {
        app.content.pack_start(&para("None yet. Right-click any video → Save to playlist.", &["mt-dim"]), false, false, 0);
    } else {
        let fb = flowbox();
        for p in &pls {
            let first = p.items.iter().find_map(|i| lib.videos.get(i).cloned());
            fb.insert(&playlist_tile(app, &p.name, p.items.len(), first, Route::UserPlaylist(p.id.clone())), -1);
        }
        app.content.pack_start(&fb, false, false, 0);
    }
    let mut from_folders: HashMap<String, Vec<Arc<Video>>> = HashMap::new();
    for v in lib.videos.values().filter(|v| !v.archived) {
        if let Some(p) = &v.playlist {
            from_folders.entry(p.clone()).or_default().push(v.clone());
        }
    }
    drop(lib);
    if !from_folders.is_empty() {
        section(&app.content, "From playlist downloads");
        let mut list: Vec<(String, Vec<Arc<Video>>)> = from_folders.into_iter().collect();
        list.sort_by_key(|a| a.0.to_lowercase());
        let fb = flowbox();
        for (name, mut vids) in list {
            sort_videos(&mut vids, "playlist");
            fb.insert(&playlist_tile(app, &name, vids.len(), vids.first().cloned(), Route::FolderPlaylist(name.clone())), -1);
        }
        app.content.pack_start(&fb, false, false, 0);
    }
}

fn playlist_tile(app: &Rc<App>, name: &str, n: usize, first: Option<Arc<Video>>, route: Route) -> gtk::Widget {
    let card = vbox(6);
    card.set_size_request(THUMB_W, -1);
    let ov = match first {
        Some(v) => thumb_frame(app, Src::Video(v), THUMB_W, THUMB_H).0,
        None => {
            let f = gtk::EventBox::new();
            f.set_size_request(THUMB_W, THUMB_H);
            add_class(&f, "mt-thumb");
            let o = gtk::Overlay::new();
            o.add(&f);
            o
        }
    };
    let b = label(&format!("▶ {n} video{}", if n == 1 { "" } else { "s" }), &["mt-badge"]);
    b.set_halign(gtk::Align::End);
    b.set_valign(gtk::Align::End);
    ov.add_overlay(&b);
    card.pack_start(&ov, false, false, 0);
    card.pack_start(&wrap_label(name, 2, 34, &["mt-card-title"]), false, false, 0);
    let app2 = app.clone();
    let eb = clickable(&card, move || app2.go(route.clone()), None);
    add_class(&eb, "mt-card");
    eb.upcast()
}

pub fn folder_playlist(app: &Rc<App>, name: &str) {
    let mut vids: Vec<Arc<Video>> = active_videos(app).into_iter().filter(|v| v.playlist.as_deref() == Some(name)).collect();
    sort_videos(&mut vids, "playlist");
    let actions = page_header(&app.content, name, &format!("{} videos · from a playlist download", vids.len()));
    play_buttons(app, &actions, vids.iter().map(|v| v.id.clone()).collect(), name);
    select_button(app, &actions);
    video_grid(app, &app.content, vids, name, true);
}

pub fn user_playlist(app: &Rc<App>, id: &str) {
    let core = &app.core;
    let Some(pl) = core.playlists.read(|p| p.playlists.iter().find(|p| p.id == id).cloned()) else {
        empty_state(&app.content, "Playlist not found", "");
        return;
    };
    let vids: Vec<Option<Arc<Video>>> = {
        let d = core.lib.read();
        pl.items.iter().map(|i| d.videos.get(i).cloned()).collect()
    };
    let present: Vec<Arc<Video>> = vids.iter().flatten().cloned().collect();
    let total: f64 = present.iter().filter_map(|v| v.duration).sum();
    let mut sub = format!("{} videos · {}", pl.items.len(), fmt_duration(Some(total)));
    if !pl.description.is_empty() {
        sub = format!("{}\n{sub}", pl.description);
    }
    let actions = page_header(&app.content, &pl.name, &sub);
    play_buttons(app, &actions, present.iter().map(|v| v.id.clone()).collect(), &pl.name);
    let edit = icon_button("document-edit-symbolic", "Edit", "mt-pill");
    {
        let (app, pl) = (app.clone(), pl.clone());
        edit.connect_clicked(move |_| {
            if let Some((name, desc)) = ask_name_desc(&app, "Edit playlist", "Name", &pl.name, &pl.description, "_Save", "") {
                if name.is_empty() {
                    return;
                }
                app.core.playlists.update(|p| {
                    if let Some(x) = p.playlists.iter_mut().find(|x| x.id == pl.id) {
                        x.name = name;
                        x.description = desc;
                        x.updated = now();
                    }
                });
                app.refresh_sidebar();
                app.rerender_in_place();
            }
        });
    }
    let del = icon_button("user-trash-symbolic", "Delete", "mt-pill");
    {
        let (app, pl) = (app.clone(), pl.clone());
        del.connect_clicked(move |_| {
            if confirm(&app, &format!("Delete the playlist “{}”?", pl.name), "Only the playlist is deleted. The videos stay in your library.", "_Delete") {
                app.core.playlists.update(|p| p.playlists.retain(|x| x.id != pl.id));
                app.refresh_sidebar();
                app.history.borrow_mut().retain(|r| *r != Route::UserPlaylist(pl.id.clone()));
                app.go(Route::Playlists);
            }
        });
    }
    actions.pack_start(&edit, false, false, 0);
    actions.pack_start(&del, false, false, 0);
    if pl.items.is_empty() {
        empty_state(&app.content, "This playlist is empty", "Right-click a video → Save to playlist, or use Select on any page.");
        return;
    }
    let queue = Queue { label: pl.name.clone(), ids: present.iter().map(|v| v.id.clone()).collect() };
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    let n = pl.items.len();
    for (i, (item, v)) in pl.items.iter().zip(vids.iter()).enumerate() {
        let row = hbox(10);
        row.pack_start(&label(&format!("{}", i + 1), &["mt-dim"]), false, false, 4);
        match v {
            Some(v) => {
                let r = video_row(app, v, 168, 94);
                let (app2, vid, q) = (app.clone(), v.id.clone(), queue.clone());
                let menu = {
                    let (app, v) = (app.clone(), v.clone());
                    Box::new(move |w: &gtk::EventBox| video_menu(&app, &v, w)) as Box<dyn Fn(&gtk::EventBox)>
                };
                let eb = clickable(&r, move || app2.play(&vid, Some(q.clone())), Some(menu));
                row.pack_start(&eb, true, true, 0);
            }
            None => {
                row.pack_start(&para(&format!("Missing video ({item}) — not in any library right now (drive unplugged, or the file was deleted)."), &["mt-dim"]), true, true, 0);
            }
        }
        let btns = hbox(4);
        btns.set_valign(gtk::Align::Center);
        for (icon, tip, delta) in [("go-up-symbolic", "Move up", -1i64), ("go-down-symbolic", "Move down", 1), ("list-remove-symbolic", "Remove from playlist", 0)] {
            let b = icon_button(icon, "", "mt-flat");
            b.set_tooltip_text(Some(tip));
            if (delta == -1 && i == 0) || (delta == 1 && i + 1 == n) {
                b.set_sensitive(false);
            }
            let (app2, pid) = (app.clone(), pl.id.clone());
            b.connect_clicked(move |_| {
                let mut removed = None;
                app2.core.playlists.update(|p| {
                    if let Some(x) = p.playlists.iter_mut().find(|x| x.id == pid) {
                        if delta == 0 {
                            if i < x.items.len() {
                                removed = Some((i, x.items.remove(i)));
                            }
                        } else {
                            let j = (i as i64 + delta) as usize;
                            if j < x.items.len() {
                                x.items.swap(i, j);
                            }
                        }
                        x.updated = now();
                    }
                });
                app2.rerender_in_place();
                if let Some((idx, vid)) = removed {
                    undo_toast(&app2, &pid, idx, vid);
                }
            });
            btns.pack_start(&b, false, false, 0);
        }
        row.pack_end(&btns, false, false, 0);
        let lr = gtk::ListBoxRow::new();
        lr.set_activatable(false);
        add_class(&lr, "mt-row");
        lr.add(&row);
        list.add(&lr);
    }
    app.content.pack_start(&list, false, false, 0);
}

fn undo_toast(app: &Rc<App>, pid: &str, idx: usize, vid: String) {
    let undo = button("Undo remove", "mt-pill");
    let (app2, pid2) = (app.clone(), pid.to_string());
    let header = app.content.children().into_iter().next();
    if let Some(h) = header.and_then(|h| h.downcast::<gtk::Box>().ok()) {
        if let Some(actions) = h.children().last().and_then(|a| a.clone().downcast::<gtk::Box>().ok()) {
            actions.pack_start(&undo, false, false, 0);
            undo.show();
        }
    }
    undo.connect_clicked(move |_| {
        app2.core.playlists.update(|p| {
            if let Some(x) = p.playlists.iter_mut().find(|x| x.id == pid2) {
                let at = idx.min(x.items.len());
                x.items.insert(at, vid.clone());
            }
        });
        app2.rerender_in_place();
    });
}

// ---- search ------------------------------------------------------------------------------------

pub fn search(app: &Rc<App>, q: &str) {
    let core = &app.core;
    let words: Vec<String> = q.to_lowercase().split_whitespace().map(String::from).collect();
    let mut scored: Vec<(i32, Arc<Video>)> = vec![];
    for v in active_videos(app) {
        let title = v.title.to_lowercase();
        let chan = v.channel.clone().unwrap_or_default().to_lowercase();
        let folder = core.folder_label(&v.folder).to_lowercase();
        let tags = v.tags.join(" ").to_lowercase();
        let hay = format!("{title} {chan} {folder} {tags} {}", v.filename.to_lowercase());
        if !words.iter().all(|w| hay.contains(w.as_str())) {
            continue;
        }
        let mut s = 0;
        for w in &words {
            if title.contains(w.as_str()) {
                s += 3;
            }
            if chan.contains(w.as_str()) {
                s += 2;
            }
        }
        scored.push((s, v));
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.added.total_cmp(&a.1.added)));
    let actions = page_header(&app.content, &format!("Results for “{q}”"), &format!("{} videos", scored.len()));
    select_button(app, &actions);
    // matching folders and channels as chips
    let chips = gtk::FlowBox::new();
    chips.set_selection_mode(gtk::SelectionMode::None);
    chips.set_max_children_per_line(8);
    let mut n_chips = 0;
    let folder_keys: Vec<String> = core.lib.read().folders.keys().cloned().collect();
    for k in folder_keys {
        let l = core.folder_label(&k);
        if words.iter().all(|w| l.to_lowercase().contains(w.as_str())) && n_chips < 12 {
            let b = icon_button("folder-symbolic", &core.path_label(&k), "mt-chip");
            let app2 = app.clone();
            b.connect_clicked(move |_| app2.go(Route::Folder(k.clone())));
            chips.insert(&b, -1);
            n_chips += 1;
        }
    }
    let mut seen = std::collections::HashSet::new();
    for (_, v) in &scored {
        if let (Some(c), Some(k)) = (&v.channel, &v.channel_key) {
            if words.iter().all(|w| c.to_lowercase().contains(w.as_str())) && seen.insert(k.clone()) && n_chips < 20 {
                let b = icon_button("avatar-default-symbolic", c, "mt-chip");
                let (app2, k2) = (app.clone(), k.clone());
                b.connect_clicked(move |_| app2.go(Route::Channel(k2.clone())));
                chips.insert(&b, -1);
                n_chips += 1;
            }
        }
    }
    if n_chips > 0 {
        app.content.pack_start(&chips, false, false, 0);
    }
    if scored.is_empty() {
        empty_state(&app.content, "Nothing found", "Search looks at titles, channels, folder names, tags and filenames.");
        return;
    }
    video_grid(app, &app.content, scored.into_iter().map(|x| x.1).collect(), &format!("Search: {q}"), true);
}

// ---- libraries ---------------------------------------------------------------------------------

pub fn add_library(app: &Rc<App>) {
    let Some(dir) = choose_dir(app, "Choose a folder of downloaded videos") else { return };
    let core = &app.core;
    let mut libs = core.libconfig.read(|c| c.libraries.clone());
    let path = dir.to_string_lossy().into_owned();
    if libs.iter().any(|l| l.path == path) {
        message(app, "That folder is already a library", &path, false);
        return;
    }
    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(path.clone());
    let Some(name) = ask_text(app, "Name this library", "Shown in the sidebar and on the Folders page:", &name, "_Add") else { return };
    let id = unique_lib_id(&name, &libs);
    libs.push(LibConf { id, name, path });
    core.save_libraries(libs);
    app.toast("Library added — scanning…");
    app.rerender_in_place();
}

pub fn import_v1(app: &Rc<App>) {
    let Some(dir) = choose_dir(app, "Choose MeTube 1's data folder (the one with state.json)") else { return };
    let core = &app.core;
    match crate::import_v1(&dir, &core.data_dir) {
        Ok(n) => {
            message(app, "Imported", &format!("Copied {n} files. Restart MeTube to load your watch progress, playlists and feeds."), false);
        }
        Err(e) => message(app, "Couldn't import", &e, true),
    }
}

pub fn libraries(app: &Rc<App>) {
    let core = &app.core;
    let actions = page_header(&app.content, "Libraries", "Folders MeTube shows videos from. Removing one only takes it off this list — no files are touched.");
    let add = icon_button("list-add-symbolic", "Add library…", "mt-primary");
    {
        let app = app.clone();
        add.connect_clicked(move |_| add_library(&app));
    }
    let imp = icon_button("document-open-symbolic", "Import from MeTube 1…", "mt-pill");
    {
        let app = app.clone();
        imp.connect_clicked(move |_| import_v1(&app));
    }
    actions.pack_start(&imp, false, false, 0);
    actions.pack_start(&add, false, false, 0);
    let libs = core.libconfig.read(|c| c.libraries.clone());
    let (stats, scanned_at) = {
        let d = core.lib.read();
        let mut s: HashMap<usize, (usize, u64)> = HashMap::new();
        for v in d.videos.values() {
            let e = s.entry(v.root).or_default();
            e.0 += 1;
            e.1 += v.size;
        }
        (s, d.last_scan)
    };
    for (i, l) in libs.iter().enumerate() {
        let b = hbox(12);
        add_class(&b, "mt-panel");
        b.pack_start(&gtk::Image::from_icon_name(Some("drive-harddisk-symbolic"), gtk::IconSize::Dialog), false, false, 0);
        let text = vbox(3);
        text.pack_start(&label(&l.name, &["mt-h2"]), false, false, 0);
        text.pack_start(&label(&l.path, &["mt-dim"]), false, false, 0);
        let exists = std::path::Path::new(&l.path).is_dir();
        let (n, size) = stats.get(&i).copied().unwrap_or_default();
        text.pack_start(
            &label(&if exists { format!("{n} videos · {}", fmt_size(size)) } else { "Not found — is the drive unplugged?".into() }, if exists { &[] } else { &["mt-title"] }),
            false,
            false,
            0,
        );
        b.pack_start(&text, true, true, 0);
        let btns = hbox(6);
        btns.set_valign(gtk::Align::Center);
        let open = button("Open", "mt-pill");
        let p = l.path.clone();
        open.connect_clicked(move |_| open_external(&p));
        let rename = button("Rename", "mt-pill");
        {
            let (app, id) = (app.clone(), l.id.clone());
            rename.connect_clicked(move |_| {
                let mut libs = app.core.libconfig.read(|c| c.libraries.clone());
                let Some(lib) = libs.iter_mut().find(|x| x.id == id) else { return };
                if let Some(n) = ask_text(&app, "Rename library", "", &lib.name.clone(), "_Save") {
                    lib.name = n;
                    app.core.save_libraries(libs);
                }
            });
        }
        let remove = button("Remove", "mt-pill");
        {
            let (app, id, name) = (app.clone(), l.id.clone(), l.name.clone());
            remove.connect_clicked(move |_| {
                if confirm(&app, &format!("Remove “{name}” from MeTube?"), "The folder and its videos stay on disk. You can add it again later.", "_Remove") {
                    let libs: Vec<LibConf> = app.core.libconfig.read(|c| c.libraries.iter().filter(|x| x.id != id).cloned().collect());
                    app.core.save_libraries(libs);
                }
            });
        }
        btns.pack_start(&open, false, false, 0);
        btns.pack_start(&rename, false, false, 0);
        btns.pack_start(&remove, false, false, 0);
        b.pack_end(&btns, false, false, 0);
        app.content.pack_start(&b, false, false, 0);
    }
    if libs.is_empty() {
        empty_state(&app.content, "No libraries yet", "Add the folder where your downloaded videos are.");
    }
    if scanned_at > 0.0 {
        app.content.pack_start(&label(&format!("Last scanned {}", fmt_ago(scanned_at)), &["mt-dim"]), false, false, 0);
    }
    app.content.pack_start(
        &para(&format!("MeTube {} keeps its own data (watch progress, playlists, feeds, caches) in {}", crate::VERSION, core.data_dir.display()), &["mt-dim"]),
        false,
        false,
        0,
    );
}

// ---- tidy up -----------------------------------------------------------------------------------

pub fn tidy(app: &Rc<App>) {
    let core = &app.core;
    let t = core.lib.read().tidy.clone();
    page_header(
        &app.content,
        "Tidy up",
        "Find leftovers, duplicates and videos missing their info. Archiving moves files into an “archived” folder inside the same library — nothing is ever deleted.",
    );

    // ---- metadata fetch
    let fs = core.fetcher.state();
    if t.meta_missing > 0 || t.meta_failed > 0 || fs.running {
        let panel = vbox(8);
        add_class(&panel, "mt-panel");
        panel.pack_start(&label("Videos with only a filename", &["mt-h2"]), false, false, 0);
        panel.pack_start(
            &para(&format!("{} videos have a YouTube ID in their filename but no info file. MeTube can fetch their real title, channel, upload date, description and thumbnail once (needs yt-dlp and internet). {} couldn't be fetched before (deleted or private videos).", t.meta_missing, t.meta_failed), &[]),
            false,
            false,
            0,
        );
        let status = label("", &["mt-dim"]);
        let bar = gtk::ProgressBar::new();
        add_class(&bar, "mt-dlbar");
        let btns = hbox(8);
        let fetch = button("Fetch missing info", "mt-primary");
        let retry = button("Retry the failed ones", "mt-pill");
        let stop = button("Stop", "mt-pill");
        btns.pack_start(&fetch, false, false, 0);
        if t.meta_failed > 0 {
            btns.pack_start(&retry, false, false, 0);
        }
        btns.pack_start(&stop, false, false, 0);
        panel.pack_start(&btns, false, false, 0);
        panel.pack_start(&bar, false, false, 0);
        panel.pack_start(&status, false, false, 0);
        app.content.pack_start(&panel, false, false, 0);
        for (b, retry_failed) in [(&fetch, false), (&retry, true)] {
            let app2 = app.clone();
            b.connect_clicked(move |_| {
                if let Err(e) = app2.core.fetcher.start(app2.core.lib.clone(), retry_failed) {
                    message(&app2, "Couldn't start", &e, true);
                }
            });
        }
        {
            let app2 = app.clone();
            stop.connect_clicked(move |_| app2.core.fetcher.stop());
        }
        let update = {
            let (status, bar, fetch, retry, stop) = (status.clone(), bar.clone(), fetch.clone(), retry.clone(), stop.clone());
            move |app: &Rc<App>| {
                let s = app.core.fetcher.state();
                fetch.set_sensitive(!s.running);
                retry.set_sensitive(!s.running);
                stop.set_visible(s.running);
                bar.set_visible(s.running || s.done > 0);
                bar.set_fraction(if s.total > 0 { s.done as f64 / s.total as f64 } else { 0.0 });
                let mut text = if s.running || s.done > 0 { format!("{}/{} checked · {} found · {} unavailable", s.done, s.total, s.ok, s.failed) } else { String::new() };
                if let Some(e) = &s.error {
                    text = format!("{text}\n{e}");
                }
                status.set_text(text.trim());
            }
        };
        update(app);
        stop.set_no_show_all(true);
        bar.set_no_show_all(true);
        *app.live.borrow_mut() = Some(Box::new(update));
    }

    if t.leftovers.is_empty() && t.duplicates.is_empty() && t.empty_folders.is_empty() {
        empty_state(&app.content, "All tidy", "No leftover download files or duplicates found.");
    }

    // ---- leftovers
    if !t.leftovers.is_empty() {
        let size: u64 = t.leftovers.iter().map(|f| f.size).sum();
        let actions = section(&app.content, &format!("Leftover files ({}, {})", t.leftovers.len(), fmt_size(size)));
        app.content.pack_start(&para("Pieces of downloads that never finished (.part, .ytdl, unmerged .f137 files) and temporary sync files.", &["mt-dim"]), false, false, 0);
        let checks = file_checklist(app, &t.leftovers, |_| true);
        archive_button(app, &actions, checks, "Archive selected");
    }

    // ---- duplicates
    if !t.duplicates.is_empty() {
        let extra: u64 = t.duplicates.iter().flat_map(|g| g.items.iter().filter(|i| !i.keep)).map(|i| i.size).sum();
        let actions = section(&app.content, &format!("Duplicates ({} videos, {} could be freed)", t.duplicates.len(), fmt_size(extra)));
        app.content.pack_start(
            &para("The copy marked KEEP has a YouTube ID, the best resolution, is filed in a folder and is the biggest. The others are ticked for archiving — untick anything you want to keep.", &["mt-dim"]),
            false,
            false,
            0,
        );
        let all_checks: Rc<RefCell<Vec<(gtk::CheckButton, TidyFile)>>> = Rc::new(RefCell::new(vec![]));
        for g in &t.duplicates {
            let gb = vbox(4);
            add_class(&gb, "mt-panel");
            gb.pack_start(&label(&format!("{}  ·  {}", g.title, g.reason), &["mt-title"]), false, false, 0);
            for it in &g.items {
                let row = hbox(8);
                let cb = gtk::CheckButton::new();
                cb.set_active(!it.keep);
                row.pack_start(&cb, false, false, 0);
                if it.keep {
                    row.pack_start(&label("KEEP", &["mt-badge", "mt-badge-blue"]), false, false, 0);
                }
                let text = format!(
                    "{}  —  {} · {}{}{}",
                    it.name,
                    app.core.path_label(&it.folder),
                    fmt_size(it.size),
                    it.height.map(|h| format!(" · {h}p")).unwrap_or_default(),
                    if it.has_id { "" } else { " · no ID" }
                );
                let l = label(&text, &[]);
                l.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
                row.pack_start(&l, true, true, 0);
                if let Some(id) = &it.video_id {
                    let play = icon_button("media-playback-start-symbolic", "", "mt-flat");
                    let (app2, id2) = (app.clone(), id.clone());
                    play.connect_clicked(move |_| app2.play(&id2, None));
                    row.pack_end(&play, false, false, 0);
                }
                gb.pack_start(&row, false, false, 0);
                all_checks.borrow_mut().push((cb, it.clone()));
            }
            app.content.pack_start(&gb, false, false, 0);
        }
        archive_button(app, &actions, all_checks, "Archive ticked duplicates");
    }

    // ---- empty folders
    if !t.empty_folders.is_empty() {
        section(&app.content, &format!("Empty folders ({})", t.empty_folders.len()));
        app.content.pack_start(&para("These folders have nothing in them. MeTube doesn't delete folders; remove them in your file manager if you don't need them.", &["mt-dim"]), false, false, 0);
        let fb = gtk::FlowBox::new();
        fb.set_selection_mode(gtk::SelectionMode::None);
        fb.set_max_children_per_line(6);
        for k in &t.empty_folders {
            let b = icon_button("folder-symbolic", &app.core.path_label(k), "mt-chip");
            let p = app.core.lib.folder_path(k).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            b.connect_clicked(move |_| open_external(&p));
            fb.insert(&b, -1);
        }
        app.content.pack_start(&fb, false, false, 0);
    }
    if t.no_id > 0 {
        app.content.pack_start(&para(&format!("{} videos have no YouTube ID in their filename, so their info can't be looked up. They're still playable and searchable by filename.", t.no_id), &["mt-dim"]), false, false, 0);
    }
}

fn file_checklist(app: &Rc<App>, files: &[TidyFile], default: impl Fn(&TidyFile) -> bool) -> Rc<RefCell<Vec<(gtk::CheckButton, TidyFile)>>> {
    let checks = Rc::new(RefCell::new(vec![]));
    let list = vbox(2);
    add_class(&list, "mt-panel");
    for f in files {
        let row = hbox(8);
        let cb = gtk::CheckButton::new();
        cb.set_active(default(f));
        row.pack_start(&cb, false, false, 0);
        let l = label(&format!("{}  —  {} · {}", f.name, app.core.path_label(&f.folder), fmt_size(f.size)), &[]);
        l.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        row.pack_start(&l, true, true, 0);
        list.pack_start(&row, false, false, 0);
        checks.borrow_mut().push((cb, f.clone()));
    }
    app.content.pack_start(&list, false, false, 0);
    checks
}

fn archive_button(app: &Rc<App>, actions: &gtk::Box, checks: Rc<RefCell<Vec<(gtk::CheckButton, TidyFile)>>>, text: &str) {
    let b = icon_button("folder-templates-symbolic", text, "mt-primary");
    let app2 = app.clone();
    b.connect_clicked(move |_| {
        let files: Vec<TidyFile> = checks.borrow().iter().filter(|(c, _)| c.is_active()).map(|(_, f)| f.clone()).collect();
        if files.is_empty() {
            return;
        }
        let size: u64 = files.iter().map(|f| f.size).sum();
        if !confirm(
            &app2,
            &format!("Archive {} files ({})?", files.len(), fmt_size(size)),
            "They move into the “archived” folder of their library, keeping their sub-folder. Nothing is deleted — delete that folder yourself when you're sure.",
            "_Archive",
        ) {
            return;
        }
        let core = app2.core.clone();
        let app3 = app2.clone();
        bg(move || core.lib.archive(&files), move |(n, errs)| {
            if !errs.is_empty() {
                message(&app3, &format!("Archived {n}, but some couldn't be moved"), &errs.join("\n"), true);
            } else {
                app3.toast(&format!("Archived {n} files"));
            }
            app3.core.lib.scan_in_background();
        });
    });
    actions.pack_start(&b, false, false, 0);
}
