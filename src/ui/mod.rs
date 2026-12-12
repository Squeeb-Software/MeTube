//! The GTK3 window: sidebar, top bar, page navigation, selection bar and the timers that keep it live.

mod cards;
mod dl;
mod feedpage;
mod pages;
mod thumbs;
mod watch;
mod widgets;

use crate::Core;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use widgets::*;

pub const LOGO_SVG: &str = include_str!("../../packaging/metube.svg");

#[derive(Clone, PartialEq, Debug)]
pub enum Route {
    Home,
    Videos,
    Folders,
    Folder(String),
    Channels,
    Channel(String),
    Playlists,
    FolderPlaylist(String),
    UserPlaylist(String),
    Search(String),
    Feeds,
    Downloads,
    Libraries,
    Tidy,
    Watch(String),
}

#[derive(Clone, Debug, Default)]
pub struct Queue {
    pub label: String,
    pub ids: Vec<String>,
}

pub struct FeedFilter {
    pub feed: Option<String>,
    pub query: String,
    pub hide_have: bool,
    pub hide_shorts: bool,
}

pub struct App {
    pub core: Arc<Core>,
    pub window: gtk::ApplicationWindow,
    pub stack: gtk::Stack,
    pub scroller: gtk::ScrolledWindow,
    pub content: gtk::Box,
    pub sidebar_scroll: gtk::ScrolledWindow,
    pub nav: gtk::ListBox,
    pub side_playlists: gtk::ListBox,
    pub side_pl_label: gtk::Label,
    pub topbar: gtk::Box,
    pub search: gtk::SearchEntry,
    pub status: gtk::Label,
    pub dl_label: gtk::Label,
    pub back_btn: gtk::Button,
    pub selbar: gtk::Revealer,
    pub selbar_label: gtk::Label,
    pub toast_label: gtk::Label,
    pub toast_rev: gtk::Revealer,
    pub toast_seq: Cell<u64>,
    pub route: RefCell<Route>,
    pub history: RefCell<Vec<Route>>,
    pub queue: RefCell<Option<Queue>>,
    pub thumbs: Rc<thumbs::ThumbLoader>,
    pub watch: watch::WatchView,
    pub select_mode: Cell<bool>,
    pub selected: RefCell<HashSet<String>>,
    pub page_ids: RefCell<Vec<String>>,
    pub grid_pages: Cell<usize>,
    pub live: RefCell<Option<Box<dyn Fn(&Rc<App>)>>>,
    pub seen_lib_gen: Cell<u64>,
    pub sort: RefCell<String>,
    pub hide_watched: Cell<bool>,
    pub deep_folder: Cell<bool>,
    pub feed_filter: RefCell<FeedFilter>,
    pub last_folder: RefCell<Option<String>>,
    pub nav_routes: Vec<Route>,
}

const NAV: &[(&str, &str)] = &[
    ("go-home-symbolic", "Home"),
    ("video-x-generic-symbolic", "All videos"),
    ("folder-symbolic", "Folders"),
    ("avatar-default-symbolic", "Channels"),
    ("view-list-symbolic", "Playlists"),
    ("application-rss+xml-symbolic", "Feeds"),
    ("folder-download-symbolic", "Downloads"),
    ("drive-harddisk-symbolic", "Libraries"),
    ("edit-clear-all-symbolic", "Tidy up"),
];

pub fn run(core: Arc<Core>, opts: crate::Options) {
    let app = gtk::Application::builder().application_id(crate::APP_ID).flags(gio::ApplicationFlags::NON_UNIQUE).build();
    app.connect_activate(move |gapp| {
        build(gapp, core.clone(), opts.system_theme);
    });
    app.run_with_args::<&str>(&[]);
}

fn logo_pixbuf(size: i32) -> Option<gtk::gdk_pixbuf::Pixbuf> {
    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_static(LOGO_SVG.as_bytes()));
    gtk::gdk_pixbuf::Pixbuf::from_stream_at_scale(&stream, size, size, true, None::<&gio::Cancellable>).ok()
}

fn apply_css(system_theme: bool) {
    let settings = gtk::Settings::default().unwrap();
    if !system_theme {
        settings.set_gtk_theme_name(Some("Adwaita"));
        settings.set_gtk_application_prefer_dark_theme(true);
        if std::path::Path::new("/usr/share/icons/Adwaita").is_dir() {
            settings.set_gtk_icon_theme_name(Some("Adwaita"));
        }
    }
    let provider = gtk::CssProvider::new();
    let mut css = String::from(include_str!("style.css"));
    if !system_theme {
        css.push_str(include_str!("dark.css"));
    }
    if let Err(e) = provider.load_from_data(css.as_bytes()) {
        eprintln!("[css] {e}");
    }
    gtk::StyleContext::add_provider_for_screen(&gdk::Screen::default().unwrap(), &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
}

fn build(gapp: &gtk::Application, core: Arc<Core>, system_theme: bool) {
    apply_css(system_theme);
    let window = gtk::ApplicationWindow::new(gapp);
    window.set_title("MeTube");
    window.set_default_size(1400, 900);
    window.set_icon_name(Some("metube"));
    if let Some(pb) = logo_pixbuf(128) {
        window.set_icon(Some(&pb));
    }
    add_class(&window, "mt-window");

    // ---- top bar
    let topbar = hbox(10);
    add_class(&topbar, "mt-topbar");
    let back_btn = icon_button("go-previous-symbolic", "", "mt-flat");
    back_btn.set_tooltip_text(Some("Back (Alt+Left)"));
    topbar.pack_start(&back_btn, false, false, 0);
    let brand = hbox(6);
    if let Some(pb) = logo_pixbuf(28) {
        brand.pack_start(&gtk::Image::from_pixbuf(Some(&pb)), false, false, 0);
    }
    brand.pack_start(&label("MeTube", &["mt-brand"]), false, false, 0);
    topbar.pack_start(&brand, false, false, 4);
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some("Search titles, channels, tags…  (Ctrl+F)"));
    search.set_width_chars(46);
    add_class(&search, "mt-search");
    let search_wrap = hbox(0);
    search_wrap.set_center_widget(Some(&search));
    topbar.pack_start(&search_wrap, true, true, 0);
    let status = label("", &["mt-dim"]);
    status.set_ellipsize(gtk::pango::EllipsizeMode::End);
    status.set_max_width_chars(40);
    let rescan = icon_button("view-refresh-symbolic", "Rescan", "mt-pill");
    rescan.set_tooltip_text(Some("Look for new files in your library folders (F5)"));
    let dl_btn = gtk::Button::new();
    let dl_box = hbox(6);
    dl_box.pack_start(&gtk::Image::from_icon_name(Some("folder-download-symbolic"), gtk::IconSize::Button), false, false, 0);
    let dl_label = label("Download", &[]);
    dl_box.pack_start(&dl_label, false, false, 0);
    dl_btn.add(&dl_box);
    add_class(&dl_btn, "mt-primary");
    dl_btn.set_valign(gtk::Align::Center);
    dl_btn.set_tooltip_text(Some("Download a video or playlist with yt-dlp (or paste a link anywhere with Ctrl+V)"));
    topbar.pack_end(&rescan, false, false, 0);
    topbar.pack_end(&dl_btn, false, false, 0);
    topbar.pack_end(&status, false, false, 6);

    // ---- sidebar
    let side = vbox(0);
    add_class(&side, "mt-sidebar");
    let nav = gtk::ListBox::new();
    nav.set_selection_mode(gtk::SelectionMode::Single);
    for (icon, text) in NAV {
        let row = gtk::ListBoxRow::new();
        let b = hbox(14);
        b.pack_start(&gtk::Image::from_icon_name(Some(icon), gtk::IconSize::Menu), false, false, 0);
        b.pack_start(&label(text, &[]), false, false, 0);
        row.add(&b);
        nav.add(&row);
    }
    side.pack_start(&nav, false, false, 4);
    let side_pl_label = label("Your playlists", &["mt-side-label"]);
    side.pack_start(&side_pl_label, false, false, 0);
    let side_playlists = gtk::ListBox::new();
    side_playlists.set_selection_mode(gtk::SelectionMode::None);
    side.pack_start(&side_playlists, false, false, 0);
    let sidebar_scroll = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).width_request(230).build();
    sidebar_scroll.add(&side);
    add_class(&sidebar_scroll, "mt-sidebar");

    // ---- content
    let content = vbox(16);
    content.set_margin_top(18);
    content.set_margin_bottom(30);
    content.set_margin_start(24);
    content.set_margin_end(24);
    let scroller = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).build();
    scroller.add(&content);

    // selection bar
    let selbar = gtk::Revealer::new();
    let sb = hbox(8);
    add_class(&sb, "mt-selbar");
    let selbar_label = label("", &["mt-title"]);
    sb.pack_start(&selbar_label, false, false, 6);
    selbar.add(&sb);

    let toast_rev = gtk::Revealer::new();
    toast_rev.set_transition_type(gtk::RevealerTransitionType::SlideUp);
    toast_rev.set_halign(gtk::Align::Center);
    toast_rev.set_valign(gtk::Align::End);
    let toast_label = label("", &["mt-toast"]);
    toast_rev.add(&toast_label);

    let browse = vbox(0);
    browse.pack_start(&selbar, false, false, 0);
    browse.pack_start(&scroller, true, true, 0);
    let overlay = gtk::Overlay::new();
    overlay.add(&browse);
    overlay.add_overlay(&toast_rev);
    overlay.set_overlay_pass_through(&toast_rev, true);

    let watch_view = watch::WatchView::new();
    let stack = gtk::Stack::new();
    stack.add_named(&overlay, "browse");
    stack.add_named(&watch_view.root, "watch");

    let body = hbox(0);
    body.pack_start(&sidebar_scroll, false, false, 0);
    body.pack_start(&stack, true, true, 0);
    let main = vbox(0);
    main.pack_start(&topbar, false, false, 0);
    main.pack_start(&body, true, true, 0);
    window.add(&main);

    let thumbs = thumbs::ThumbLoader::new(core.clone());
    let app = Rc::new(App {
        core,
        window: window.clone(),
        stack,
        scroller,
        content,
        sidebar_scroll,
        nav: nav.clone(),
        side_playlists,
        side_pl_label,
        topbar,
        search: search.clone(),
        status,
        dl_label,
        back_btn: back_btn.clone(),
        selbar,
        selbar_label,
        toast_label,
        toast_rev,
        toast_seq: Cell::new(0),
        route: RefCell::new(Route::Home),
        history: RefCell::new(vec![]),
        queue: RefCell::new(None),
        thumbs,
        watch: watch_view,
        select_mode: Cell::new(false),
        selected: RefCell::new(HashSet::new()),
        page_ids: RefCell::new(vec![]),
        grid_pages: Cell::new(1),
        live: RefCell::new(None),
        seen_lib_gen: Cell::new(0),
        sort: RefCell::new("added".into()),
        hide_watched: Cell::new(false),
        deep_folder: Cell::new(false),
        feed_filter: RefCell::new(FeedFilter { feed: None, query: String::new(), hide_have: true, hide_shorts: false }),
        last_folder: RefCell::new(None),
        nav_routes: vec![
            Route::Home,
            Route::Videos,
            Route::Folders,
            Route::Channels,
            Route::Playlists,
            Route::Feeds,
            Route::Downloads,
            Route::Libraries,
            Route::Tidy,
        ],
    });
    app.build_selbar(&sb);

    {
        let app = app.clone();
        nav.connect_row_activated(move |_, row| {
            let r = app.nav_routes[row.index() as usize].clone();
            if *app.route.borrow() != r {
                app.go(r);
            }
        });
    }
    {
        let app = app.clone();
        back_btn.connect_clicked(move |_| app.back());
    }
    {
        let app = app.clone();
        rescan.connect_clicked(move |_| {
            app.core.lib.scan_in_background();
            app.thumbs.forget_all();
        });
    }
    {
        let app = app.clone();
        dl_btn.connect_clicked(move |_| dl::open_download_dialog(&app, None, None));
    }
    {
        let app = app.clone();
        search.connect_search_changed(move |s| {
            let q = s.text().trim().to_string();
            let on_search = matches!(*app.route.borrow(), Route::Search(_));
            if q.chars().count() >= 2 {
                if on_search {
                    *app.route.borrow_mut() = Route::Search(q);
                    app.render();
                } else {
                    app.go(Route::Search(q));
                }
            } else if q.is_empty() && on_search {
                app.back();
            }
        });
    }
    {
        let app = app.clone();
        window.connect_key_press_event(move |_, ev| app.on_key(ev));
    }
    {
        let app = app.clone();
        window.connect_button_press_event(move |_, ev| {
            if ev.button() == 8 {
                app.back();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    }
    {
        let app = app.clone();
        window.connect_delete_event(move |_, _| {
            app.watch.stop(&app);
            glib::Propagation::Proceed
        });
    }
    {
        let app = app.clone();
        glib::timeout_add_local(std::time::Duration::from_millis(500), move || {
            app.tick();
            glib::ControlFlow::Continue
        });
    }
    window.show_all();
    app.side_pl_label.set_no_show_all(true);
    app.refresh_sidebar();
    // METUBE_OPEN=folders | channels | feeds | downloads | tidy | libraries | playlists | videos | watch:<id>
    let start = match std::env::var("METUBE_OPEN").unwrap_or_default().as_str() {
        "videos" => Route::Videos,
        "folders" => Route::Folders,
        "channels" => Route::Channels,
        "playlists" => Route::Playlists,
        "feeds" => Route::Feeds,
        "downloads" => Route::Downloads,
        "libraries" => Route::Libraries,
        "tidy" => Route::Tidy,
        s if s.starts_with("watch:") => Route::Watch(s[6..].to_string()),
        s if s.starts_with("folder:") => Route::Folder(s[7..].to_string()),
        s if s.starts_with("search:") => Route::Search(s[7..].to_string()),
        s if s.starts_with("download:") => {
            let (app2, url) = (app.clone(), s[9..].to_string());
            glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || dl::open_download_dialog(&app2, Some(url), None));
            Route::Home
        }
        _ => Route::Home,
    };
    if start != Route::Home {
        let app2 = app.clone();
        // wait for the first scan so pages have something to show
        glib::timeout_add_local(std::time::Duration::from_millis(200), move || {
            if app2.core.lib.scanning.load(Ordering::Relaxed) {
                return glib::ControlFlow::Continue;
            }
            app2.go(start.clone());
            glib::ControlFlow::Break
        });
    } else {
        app.render();
    }
}

impl App {
    pub fn go(self: &Rc<Self>, r: Route) {
        let cur = self.route.borrow().clone();
        if cur != r {
            let mut h = self.history.borrow_mut();
            h.push(cur);
            if h.len() > 100 {
                h.remove(0);
            }
        }
        *self.route.borrow_mut() = r;
        self.grid_pages.set(1);
        self.select_mode.set(false);
        self.selected.borrow_mut().clear();
        self.render();
    }

    pub fn back(self: &Rc<Self>) {
        let prev = self.history.borrow_mut().pop();
        if let Some(p) = prev {
            *self.route.borrow_mut() = p;
            self.grid_pages.set(1);
            self.select_mode.set(false);
            self.selected.borrow_mut().clear();
            self.render();
        }
    }

    pub fn play(self: &Rc<Self>, id: &str, queue: Option<Queue>) {
        *self.queue.borrow_mut() = queue;
        if matches!(*self.route.borrow(), Route::Watch(_)) {
            *self.route.borrow_mut() = Route::Watch(id.to_string());
            self.render();
        } else {
            self.go(Route::Watch(id.to_string()));
        }
    }

    /// Rebuild the current page.
    pub fn render(self: &Rc<Self>) {
        let route = self.route.borrow().clone();
        self.back_btn.set_sensitive(!self.history.borrow().is_empty());
        // sidebar highlight
        let idx = self.nav_routes.iter().position(|r| {
            *r == route
                || matches!((r, &route), (Route::Folders, Route::Folder(_)) | (Route::Channels, Route::Channel(_)) | (Route::Playlists, Route::UserPlaylist(_)) | (Route::Playlists, Route::FolderPlaylist(_)))
        });
        match idx.and_then(|i| self.nav.row_at_index(i as i32)) {
            Some(r) => self.nav.select_row(Some(&r)),
            None => self.nav.unselect_all(),
        }
        if !matches!(route, Route::Search(_)) && !self.search.text().is_empty() {
            self.search.set_text("");
        }
        if let Route::Watch(id) = &route {
            self.stack.set_visible_child_name("watch");
            *self.live.borrow_mut() = None;
            self.watch.load(self, id);
            return;
        }
        self.watch.stop(self);
        self.stack.set_visible_child_name("browse");
        self.thumbs.clear_queue();
        *self.live.borrow_mut() = None;
        clear(&self.content);
        self.page_ids.borrow_mut().clear();
        self.update_selbar();
        self.seen_lib_gen.set(self.core.lib.generation.load(Ordering::Relaxed));
        match route {
            Route::Home => pages::home(self),
            Route::Videos => pages::videos(self),
            Route::Folders => pages::folders(self),
            Route::Folder(k) => pages::folder(self, &k),
            Route::Channels => pages::channels(self),
            Route::Channel(k) => pages::channel(self, &k),
            Route::Playlists => pages::playlists(self),
            Route::FolderPlaylist(n) => pages::folder_playlist(self, &n),
            Route::UserPlaylist(id) => pages::user_playlist(self, &id),
            Route::Search(q) => pages::search(self, &q),
            Route::Feeds => feedpage::feeds(self),
            Route::Downloads => dl::downloads_page(self),
            Route::Libraries => pages::libraries(self),
            Route::Tidy => pages::tidy(self),
            Route::Watch(_) => {}
        }
        self.content.show_all();
        self.scroller.vadjustment().set_value(0.0);
    }

    /// Re-render but keep the scroll position (after a rescan etc.).
    pub fn rerender_in_place(self: &Rc<Self>) {
        if matches!(*self.route.borrow(), Route::Watch(_)) {
            return;
        }
        let adj = self.scroller.vadjustment();
        let pos = adj.value();
        self.render();
        let adj2 = adj.clone();
        glib::idle_add_local_once(move || adj2.set_value(pos));
    }

    pub fn refresh_sidebar(self: &Rc<Self>) {
        clear(&self.side_playlists);
        let pls = self.core.playlists.read(|p| p.playlists.clone());
        self.side_pl_label.set_visible(!pls.is_empty());
        for p in pls {
            let b = hbox(12);
            b.set_margin_start(14);
            b.pack_start(&gtk::Image::from_icon_name(Some("view-list-symbolic"), gtk::IconSize::Menu), false, false, 0);
            let l = label(&p.name, &[]);
            l.set_ellipsize(gtk::pango::EllipsizeMode::End);
            b.pack_start(&l, false, false, 0);
            let app = self.clone();
            let id = p.id.clone();
            let row = gtk::ListBoxRow::new();
            row.add(&clickable(&b, move || app.go(Route::UserPlaylist(id.clone())), None));
            self.side_playlists.add(&row);
        }
        self.side_playlists.show_all();
    }

    pub fn toast(self: &Rc<Self>, text: &str) {
        self.toast_label.set_text(text);
        self.toast_rev.set_reveal_child(true);
        let seq = self.toast_seq.get() + 1;
        self.toast_seq.set(seq);
        let app = self.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(2800), move || {
            if app.toast_seq.get() == seq {
                app.toast_rev.set_reveal_child(false);
            }
        });
    }

    fn tick(self: &Rc<Self>) {
        let core = &self.core;
        // status text
        let mut parts = vec![];
        if core.lib.scanning.load(Ordering::Relaxed) {
            let p = core.lib.progress.lock().unwrap().clone();
            parts.push(if p.is_empty() { "Scanning…".to_string() } else { p });
        }
        let fs = core.fetcher.state();
        if fs.running {
            parts.push(format!("Fetching info {}/{}", fs.done, fs.total));
        }
        if core.feeds.is_refreshing(None) {
            parts.push("Refreshing feeds…".into());
        }
        self.status.set_text(&parts.join(" · "));
        let (active, pct) = core.downloads.active_count();
        self.dl_label.set_text(&match (active, pct) {
            (0, _) => "Download".to_string(),
            (n, Some(p)) => format!("Downloading {n} · {p:.0}%"),
            (n, None) => format!("Downloads ({n})"),
        });
        // library changed (scan finished, folder created…)
        let g = core.lib.generation.load(Ordering::Relaxed);
        if g != self.seen_lib_gen.get() && !core.lib.scanning.load(Ordering::Relaxed) {
            self.seen_lib_gen.set(g);
            let r = self.route.borrow().clone();
            if !matches!(r, Route::Watch(_) | Route::Feeds | Route::Downloads) && !self.select_mode.get() {
                self.rerender_in_place();
            }
        }
        let live = self.live.borrow_mut().take();
        if let Some(f) = live {
            f(self);
            let mut slot = self.live.borrow_mut();
            if slot.is_none() {
                *slot = Some(f);
            }
        }
    }

    fn focus_is_text(&self) -> bool {
        self.window.focused_widget().map(|w| w.is::<gtk::Entry>() || w.is::<gtk::TextView>()).unwrap_or(false)
    }

    fn on_key(self: &Rc<Self>, ev: &gdk::EventKey) -> glib::Propagation {
        let key = ev.keyval();
        let name = key.name().map(|n| n.to_string()).unwrap_or_default();
        let ctrl = ev.state().contains(gdk::ModifierType::CONTROL_MASK);
        let alt = ev.state().contains(gdk::ModifierType::MOD1_MASK);
        if ctrl && name == "f" {
            if self.watch.is_fullscreen() {
                self.watch.set_fullscreen(self, false);
            }
            self.search.grab_focus();
            return glib::Propagation::Stop;
        }
        if alt && name == "Left" {
            self.back();
            return glib::Propagation::Stop;
        }
        if name == "F5" {
            self.core.lib.scan_in_background();
            return glib::Propagation::Stop;
        }
        if self.focus_is_text() {
            if name == "Escape" && self.search.has_focus() {
                self.search.set_text("");
                self.window.set_focus(None::<&gtk::Widget>);
                return glib::Propagation::Stop;
            }
            return glib::Propagation::Proceed;
        }
        if ctrl && name == "v" {
            let text = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD).wait_for_text().map(|t| t.trim().to_string());
            if let Some(t) = text.filter(|t| t.starts_with("http")) {
                dl::open_download_dialog(self, Some(t), None);
                return glib::Propagation::Stop;
            }
        }
        if matches!(*self.route.borrow(), Route::Watch(_)) {
            return self.watch.on_key(self, &name, key.to_unicode(), ctrl);
        }
        if name == "BackSpace" || (name == "Escape" && !self.select_mode.get()) {
            self.back();
            return glib::Propagation::Stop;
        }
        if name == "Escape" && self.select_mode.get() {
            self.set_select_mode(false);
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    }

    // ---- selection --------------------------------------------------------------------------

    fn build_selbar(self: &Rc<Self>, sb: &gtk::Box) {
        let mk = |text: &str, icon: &str| icon_button(icon, text, "mt-pill");
        let play = mk("Play", "media-playback-start-symbolic");
        let save = mk("Save to playlist", "list-add-symbolic");
        let mv = mk("Move to folder…", "folder-symbolic");
        let watched = mk("Mark watched", "object-select-symbolic");
        let unwatched = mk("Mark unwatched", "edit-undo-symbolic");
        let all = mk("Select all", "edit-select-all-symbolic");
        let done = mk("Done", "window-close-symbolic");
        for b in [&play, &save, &mv, &watched, &unwatched, &all] {
            sb.pack_start(b, false, false, 0);
        }
        sb.pack_end(&done, false, false, 0);
        let sel = |app: &Rc<App>| app.selected.borrow().iter().cloned().collect::<Vec<String>>();
        {
            let app = self.clone();
            play.connect_clicked(move |_| {
                let ids = app.selected_in_order();
                if let Some(first) = ids.first().cloned() {
                    app.play(&first, Some(Queue { label: "Selected videos".into(), ids }));
                }
            });
        }
        {
            let app = self.clone();
            save.connect_clicked(move |_| {
                let ids = app.selected_in_order();
                if !ids.is_empty() {
                    pick_playlist(&app, &ids);
                    app.set_select_mode(false);
                }
            });
        }
        {
            let app = self.clone();
            mv.connect_clicked(move |_| {
                let ids = sel(&app);
                if !ids.is_empty() {
                    cards::move_videos_dialog(&app, ids);
                }
            });
        }
        {
            let app = self.clone();
            watched.connect_clicked(move |_| {
                app.core.set_watched(&sel(&app), true);
                app.set_select_mode(false);
            });
        }
        {
            let app = self.clone();
            unwatched.connect_clicked(move |_| {
                app.core.set_watched(&sel(&app), false);
                app.set_select_mode(false);
            });
        }
        {
            let app = self.clone();
            all.connect_clicked(move |_| {
                let ids = app.page_ids.borrow().clone();
                app.selected.borrow_mut().extend(ids);
                app.rerender_in_place();
            });
        }
        {
            let app = self.clone();
            done.connect_clicked(move |_| app.set_select_mode(false));
        }
    }

    fn selected_in_order(&self) -> Vec<String> {
        let sel = self.selected.borrow();
        let mut out: Vec<String> = self.page_ids.borrow().iter().filter(|i| sel.contains(*i)).cloned().collect();
        for s in sel.iter() {
            if !out.contains(s) {
                out.push(s.clone());
            }
        }
        out
    }

    pub fn set_select_mode(self: &Rc<Self>, on: bool) {
        self.select_mode.set(on);
        if !on {
            self.selected.borrow_mut().clear();
        }
        self.rerender_in_place();
    }

    pub fn update_selbar(&self) {
        let n = self.selected.borrow().len();
        self.selbar.set_reveal_child(self.select_mode.get());
        self.selbar_label.set_text(&if n == 0 { "Click videos to select them".to_string() } else { format!("{n} selected") });
    }
}
