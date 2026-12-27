#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use novaplay::cloud::{
    self, CloudFile, CloudSession, CloudShare, CloudShareFile,
};
use novaplay::cache;
use novaplay::cloud_stream::LocalCloudStream;
use novaplay::login;
use novaplay::models::{HistoryRecord, MediaItem, SourceCandidate};
use novaplay::player::{self, PlayerHandle, PlayerStatus};
use novaplay::sources;
use novaplay::state::{default_data_root, StateStore};
use novaplay::subtitles::{self, OnlineSubtitle};
use novaplay::text_input::{self, TextInput};
use novaplay::tmdb;
use novaplay::torrent::TorrentPlayback;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Entity, FocusHandle, FontWeight, KeyBinding,
    MouseButton, MouseDownEvent, ObjectFit, Pixels, SharedString, Window, WindowBounds,
    WindowOptions, actions, canvas, div, img, prelude::*, px, relative, rgb, size,
};
use gpui_platform::application;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::Cell;
use std::collections::HashMap;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const BG: u32 = 0x070d17;
const SIDEBAR: u32 = 0x0b1422;
const PANEL: u32 = 0x101c2e;
const PANEL_HOVER: u32 = 0x17263b;
const TEXT: u32 = 0xe6edf7;
const MUTED: u32 = 0x8ea3bf;
const FAINT: u32 = 0x5d718b;
const ACCENT: u32 = 0x7dccff;
const ACCENT_BG: u32 = 0x14314a;

actions!(
    novaplay_ui,
    [ToggleFullscreen, EscapePlayer, TogglePlay, SeekBack, SeekForward]
);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    Search,
    Cloud,
    Favorites,
    History,
    Settings,
    Detail,
    Player,
}

#[derive(Clone, Copy)]
enum SettingToggle {
    Torrentio,
    Knaben,
    QuarkShares,
    AutoSubtitles,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CloudProvider {
    Quark,
    Baidu,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PlayerMode {
    Default,
    Wide,
    Fullscreen,
    Floating,
}

impl CloudProvider {
    fn label(self) -> &'static str {
        match self {
            CloudProvider::Quark => "夸克网盘",
            CloudProvider::Baidu => "百度网盘",
        }
    }

    fn root_id(self) -> &'static str {
        match self {
            CloudProvider::Quark => "0",
            CloudProvider::Baidu => "/",
        }
    }

    fn key(self) -> &'static str {
        match self {
            CloudProvider::Quark => "quark",
            CloudProvider::Baidu => "baidu",
        }
    }
}

struct NovaPlay {
    page: Page,
    store: StateStore,
    movies: Vec<MediaItem>,
    series: Vec<MediaItem>,
    selected: Option<MediaItem>,
    loading: bool,
    error: Option<String>,
    notice: Option<String>,
    query_input: Entity<TextInput>,
    search_results: Vec<MediaItem>,
    search_loading: bool,
    search_error: Option<String>,
    search_query: String,
    sources: Vec<SourceCandidate>,
    sources_loading: bool,
    sources_error: Option<String>,
    sources_generation: u64,
    detail_loading: bool,
    detail_season: i32,
    detail_episode: i32,
    player: Option<PlayerHandle>,
    player_title: String,
    player_error: Option<String>,
    magnet: Option<TorrentPlayback>,
    cloud_session: Option<CloudSession>,
    baidu_session: Option<CloudSession>,
    cloud_provider: CloudProvider,
    cloud_files: Vec<CloudFile>,
    cloud_loading: bool,
    cloud_error: Option<String>,
    cloud_stack: Vec<(String, String)>,
    cloud_generation: u64,
    cloud_proxy: Option<LocalCloudStream>,
    share_results: Vec<CloudShare>,
    share_loading: bool,
    share_error: Option<String>,
    share_keyword: String,
    share_searched: bool,
    share_generation: u64,
    share_open_url: Option<String>,
    share_files: Vec<CloudShareFile>,
    share_files_loading: bool,
    share_files_error: Option<String>,
    share_files_generation: u64,
    share_play_pending: bool,
    playback_media_id: String,
    playback_season: i32,
    playback_episode: i32,
    last_saved_position: f64,
    player_resumed_from: Option<f64>,
    poster_paths: HashMap<String, PathBuf>,
    is_fullscreen: bool,
    theater_mode: bool,
    floating_mode: bool,
    floating_restore: Option<(i32, i32)>,
    seek_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    controls_visible: bool,
    controls_hide_deadline: Option<std::time::Instant>,
    controls_last_cursor: Option<(i32, i32)>,
    discover_tab: u8,
    search_filter: u8,
    focus_handle: FocusHandle,
    cache_usage: cache::CacheUsage,
    cache_status: Option<String>,
    saved_title_pending: usize,
    saved_title_attempted: std::collections::HashSet<String>,
    pending_history_source_id: Option<String>,
    pending_resume_position: Option<f64>,
    subtitle_results: Vec<OnlineSubtitle>,
    subtitle_loading: bool,
    subtitle_error: Option<String>,
    subtitle_message: Option<String>,
    subtitle_delay: f64,
    subtitle_generation: u64,
    subtitle_page: usize,
}

impl NovaPlay {
    fn new(cx: &mut Context<Self>) -> Self {
        let store = StateStore::open(default_data_root());
        let startup_cleanup = cache::cleanup_startup(&store.root);
        let cache_usage = cache::usage(&store.root);
        let cache_status = (startup_cleanup.bytes_freed > 0).then(|| {
            format!(
                "启动时已自动清理缓存 {}（{} 个文件）。",
                cache::format_bytes(startup_cleanup.bytes_freed),
                startup_cleanup.files_removed
            )
        });
        let query_input = cx.new(|cx| TextInput::new(cx, "搜索片名、演员、类型…"));
        let focus_handle = cx.focus_handle();
        let cloud_session = cloud::load_session(&store.root, "quark");
        let baidu_session = cloud::load_session(&store.root, "baidu");
        let mut app = Self {
            page: Page::Home,
            store,
            movies: Vec::new(),
            series: Vec::new(),
            selected: None,
            loading: false,
            error: None,
            notice: None,
            query_input,
            search_results: Vec::new(),
            search_loading: false,
            search_error: None,
            search_query: String::new(),
            sources: Vec::new(),
            sources_loading: false,
            sources_error: None,
            sources_generation: 0,
            detail_loading: false,
            detail_season: 0,
            detail_episode: 0,
            player: None,
            player_title: String::new(),
            player_error: None,
            magnet: None,
            cloud_session,
            baidu_session,
            cloud_provider: CloudProvider::Quark,
            cloud_files: Vec::new(),
            cloud_loading: false,
            cloud_error: None,
            cloud_stack: vec![("0".to_string(), "根目录".to_string())],
            cloud_generation: 0,
            cloud_proxy: None,
            share_results: Vec::new(),
            share_loading: false,
            share_error: None,
            share_keyword: String::new(),
            share_searched: false,
            share_generation: 0,
            share_open_url: None,
            share_files: Vec::new(),
            share_files_loading: false,
            share_files_error: None,
            share_files_generation: 0,
            share_play_pending: false,
            playback_media_id: String::new(),
            playback_season: 0,
            playback_episode: 0,
            last_saved_position: 0.0,
            player_resumed_from: None,
            poster_paths: HashMap::new(),
            is_fullscreen: false,
            theater_mode: false,
            floating_mode: false,
            floating_restore: None,
            seek_bounds: Rc::new(Cell::new(None)),
            controls_visible: true,
            controls_hide_deadline: None,
            controls_last_cursor: None,
            discover_tab: 0,
            search_filter: 0,
            focus_handle,
            cache_usage,
            cache_status,
            saved_title_pending: 0,
            saved_title_attempted: std::collections::HashSet::new(),
            pending_history_source_id: None,
            pending_resume_position: None,
            subtitle_results: Vec::new(),
            subtitle_loading: false,
            subtitle_error: None,
            subtitle_message: None,
            subtitle_delay: 0.0,
            subtitle_generation: 0,
            subtitle_page: 0,
        };
        app.load_discover(cx);
        app
    }

    fn load_discover(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        cx.notify();

        let task = cx.background_spawn(async move {
            let client = tmdb::http_client()?;
            let movies = tmdb::fetch_catalog(&client, "movie", "tmdb.top", None)?;
            let series = tmdb::fetch_catalog(&client, "series", "tmdb.top", None)?;
            anyhow::Ok((movies, series))
        });

        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                match result {
                    Ok((movies, series)) => {
                        this.movies = movies;
                        this.series = series;
                        this.error = None;
                        this.spawn_poster_downloads(cx);
                    }
                    Err(error) => {
                        this.error = Some(format!("{error:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn spawn_poster_downloads(&mut self, cx: &mut Context<Self>) {
        let mut urls: Vec<String> = self
            .movies
            .iter()
            .take(18)
            .chain(self.series.iter().take(18))
            .chain(self.search_results.iter().take(36))
            .map(|item| item.poster_url.clone())
            .filter(|url| !url.trim().is_empty())
            .collect();
        urls.sort();
        urls.dedup();
        let root = self.store.root.clone();
        for url in urls {
            if self.poster_paths.contains_key(&url) {
                continue;
            }
            let path = poster_cache_file(&root, &url);
            if path.is_file() {
                self.poster_paths.insert(url, path);
                continue;
            }
            let root_for_task = root.clone();
            let url_for_task = url.clone();
            let task = cx.background_spawn(async move {
                fetch_and_cache_poster(&root_for_task, &url_for_task)
            });
            cx.spawn(async move |this, cx| {
                if let Ok((url, path)) = task.await {
                    let _ = this.update(cx, |this, cx| {
                        this.poster_paths.insert(url, path);
                        cx.notify();
                    });
                }
            })
            .detach();
        }
    }

    fn load_search(&mut self, cx: &mut Context<Self>) {
        let query = self.query_input.read(cx).text().to_string();
        self.search_query = query.trim().to_string();
        self.search_filter = 0;
        self.search_error = None;
        if self.search_query.is_empty() {
            self.search_results.clear();
            self.search_loading = false;
            cx.notify();
            return;
        }

        self.search_loading = true;
        cx.notify();
        let query_for_task = self.search_query.clone();
        let task = cx.background_spawn(async move {
            let client = tmdb::http_client()?;
            tmdb::search(&client, &query_for_task, None)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.search_loading = false;
                match result {
                    Ok(mut items) => {
                        items.truncate(36);
                        this.search_results = items;
                        this.search_error = None;
                        this.spawn_poster_downloads(cx);
                    }
                    Err(error) => {
                        this.search_results.clear();
                        this.search_error = Some(format!("{error:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_shares(&mut self, cx: &mut Context<Self>) {
        let settings = self.store.state.settings.clone();
        if !settings.search_quark_shares && !settings.search_baidu_shares {
            self.share_error = Some("设置里已关闭全部云分享搜索来源；到设置打开后再试。".to_string());
            cx.notify();
            return;
        }
        let keyword = self.share_keyword.trim().to_string();
        if keyword.is_empty() {
            self.share_error = Some("没有可搜索的片名。".to_string());
            cx.notify();
            return;
        }
        self.share_loading = true;
        self.share_error = None;
        self.share_searched = true;
        self.share_open_url = None;
        self.share_files.clear();
        self.share_files_loading = false;
        self.share_files_error = None;
        self.share_play_pending = false;
        self.share_generation = self.share_generation.wrapping_add(1);
        self.share_files_generation = self.share_files_generation.wrapping_add(1);
        let generation = self.share_generation;
        cx.notify();
        let task = cx.background_spawn(async move {
            let mut shares = Vec::new();
            let mut errors = Vec::new();
            if settings.search_quark_shares {
                match cloud::search_quark_shares(&keyword) {
                    Ok(mut found) => shares.append(&mut found),
                    Err(error) => errors.push(format!("夸克：{error:#}")),
                }
            }
            if settings.search_baidu_shares {
                match cloud::search_baidu_shares(&keyword) {
                    Ok(mut found) => shares.append(&mut found),
                    Err(error) => errors.push(format!("百度：{error:#}")),
                }
            }
            if shares.is_empty() && !errors.is_empty() {
                Err(anyhow::anyhow!(errors.join("；")))
            } else {
                Ok(shares)
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if generation != this.share_generation {
                    return;
                }
                this.share_loading = false;
                match result {
                    Ok(shares) => {
                        this.share_results = shares;
                        this.share_error = None;
                    }
                    Err(error) => {
                        this.share_results.clear();
                        this.share_error = Some(format!("{error:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_share_files(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(share) = self.share_results.get(index).cloned() else {
            return;
        };
        let same_selected = self.share_open_url.as_deref() == Some(share.url.as_str());
        if same_selected {
            if self.share_files_loading || self.share_play_pending {
                return;
            }
            if self.share_files_error.is_none() {
                // Clicking the already expanded share (or its 收起 button)
                // collapses its inline file list.
                self.share_open_url = None;
                self.share_files.clear();
                self.share_files_loading = false;
                self.share_files_error = None;
                self.share_play_pending = false;
                self.share_files_generation = self.share_files_generation.wrapping_add(1);
                cx.notify();
                return;
            }
        }
        self.share_open_url = Some(share.url.clone());
        self.share_files.clear();
        self.share_files_error = None;
        self.share_files_loading = true;
        self.share_play_pending = false;
        self.share_files_generation = self.share_files_generation.wrapping_add(1);
        let generation = self.share_files_generation;
        let is_baidu = share.provider.eq_ignore_ascii_case("baidu");
        if is_baidu && self.baidu_session.is_none() {
            self.share_files_loading = false;
            self.share_files_error =
                Some("解析百度云分享需要先登录百度网盘（网盘页点「登录百度网盘」）。".to_string());
            cx.notify();
            return;
        }
        let baidu_cookie = self.baidu_session.as_ref().map(|session| session.cookie.clone());
        cx.notify();
        let task = cx.background_spawn(async move {
            if is_baidu {
                cloud::list_baidu_share_files(&share, baidu_cookie.as_deref().unwrap_or(""))
            } else {
                cloud::list_quark_share_files(&share)
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if generation != this.share_files_generation {
                    return;
                }
                this.share_files_loading = false;
                match result {
                    Ok(files) => {
                        this.share_files = files;
                        this.share_files_error = None;
                    }
                    Err(error) => {
                        this.share_files.clear();
                        this.share_files_error = Some(format!("{error:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_search(&self, cx: &mut Context<Self>) -> AnyElement {
        let input = div()
            .flex_1()
            .flex()
            .flex_col()
            .child(self.query_input.clone());
        let search_button = div()
            .id("search-submit")
            .h(px(42.))
            .px_5()
            .rounded_md()
            .bg(rgb(ACCENT))
            .text_color(rgb(0x06111e))
            .font_weight(FontWeight::SEMIBOLD)
            .flex()
            .items_center()
            .cursor_pointer()
            .hover(|style| style.bg(rgb(0xa8deff)))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.load_search(cx)))
            .child("搜索");

        let mut body = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_3xl().font_weight(FontWeight::BOLD).text_color(rgb(TEXT)).child("搜索"))
            .child(div().text_sm().text_color(rgb(MUTED)).child("在线 TMDB 搜索 · 支持中文输入（IME）· 电影 / 剧集筛选"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded_lg()
                    .bg(rgb(PANEL))
                    .border_1()
                    .border_color(rgb(0x1c2d48))
                    .p_2()
                    .child(input)
                    .child(search_button),
            );

        if self.search_loading {
            body = body.child(div().text_sm().text_color(rgb(MUTED)).child(format!("正在搜索「{}」…", self.search_query)));
        }
        if let Some(error) = &self.search_error {
            body = body.child(
                div()
                    .rounded_lg()
                    .bg(rgb(0x32141c))
                    .border_1()
                    .border_color(rgb(0x6b2d3e))
                    .p_3()
                    .text_sm()
                    .text_color(rgb(0xffc0cc))
                    .child(format!("搜索失败：{error}")),
            );
        }
        if !self.search_loading && self.search_error.is_none() && !self.search_query.is_empty() {
            if self.search_results.is_empty() {
                body = body.child(
                    div()
                        .rounded_lg()
                        .bg(rgb(PANEL))
                        .p_4()
                        .text_sm()
                        .text_color(rgb(MUTED))
                        .child(format!(
                            "没有找到「{}」相关结果。换个片名、演员或类型试试。",
                            self.search_query
                        )),
                );
            } else {
                let total = self.search_results.len();
                let movie_count = self
                    .search_results
                    .iter()
                    .filter(|item| !item.is_series())
                    .count();
                let series_count = total - movie_count;
                let filter = self.search_filter.min(2);
                let filtered: Vec<MediaItem> = self
                    .search_results
                    .iter()
                    .filter(|item| match filter {
                        1 => !item.is_series(),
                        2 => item.is_series(),
                        _ => true,
                    })
                    .cloned()
                    .collect();
                let mut tabs = div().flex().items_center().gap_2();
                for (value, label, count) in [
                    (0u8, "全部", total),
                    (1u8, "电影", movie_count),
                    (2u8, "剧集", series_count),
                ] {
                    let active = filter == value;
                    tabs = tabs.child(
                        div()
                            .id(format!("search-filter-{value}"))
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .bg(if active { rgb(ACCENT_BG) } else { rgb(PANEL) })
                            .border_1()
                            .border_color(if active { rgb(ACCENT) } else { rgb(0x1c2d48) })
                            .text_xs()
                            .text_color(if active { rgb(ACCENT) } else { rgb(MUTED) })
                            .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(PANEL_HOVER)))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.search_filter = value;
                                cx.notify();
                            }))
                            .child(format!("{label} {count}")),
                    );
                }
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .flex_wrap()
                        .child(div().text_sm().text_color(rgb(TEXT)).child(format!(
                            "找到 {} 条「{}」相关结果",
                            total, self.search_query
                        )))
                        .child(tabs),
                );
                if filtered.is_empty() {
                    body = body.child(div().text_sm().text_color(rgb(MUTED)).child("当前筛选下没有结果。"));
                } else {
                    body = body.child(self.render_cards("", &filtered, cx));
                }
            }
        } else if self.search_query.is_empty() && !self.search_loading {
            body = body.child(
                div()
                    .rounded_lg()
                    .bg(rgb(PANEL))
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_sm().text_color(rgb(TEXT)).child("输入片名、演员或类型后点「搜索」"))
                    .child(div().text_xs().text_color(rgb(MUTED)).child(
                        "支持中文输入法（IME）；结果可按「全部 / 电影 / 剧集」切换筛选。",
                    )),
            );
        }
        body.into_any_element()
    }

    fn open_detail(&mut self, id: &str, cx: &mut Context<Self>) {
        self.player = None;
        self.magnet = None;
        self.cloud_proxy = None;
        let item = self
            .movies
            .iter()
            .chain(self.series.iter())
            .chain(self.search_results.iter())
            .find(|item| item.id.eq_ignore_ascii_case(id))
            .cloned();
        match item {
            Some(item) => {
                self.show_detail_item(item, cx);
            }
            None => {
                self.notice = Some("没有找到这个条目（片源/详情加载将在下一步接入）".to_string());
            }
        }
        cx.notify();
    }

    fn show_detail_item(&mut self, item: MediaItem, cx: &mut Context<Self>) {
        self.player = None;
        self.magnet = None;
        self.cloud_proxy = None;
        self.share_keyword = if !item.title.trim().is_empty() {
            item.title.clone()
        } else {
            item.original_title.clone()
        };
        self.share_results.clear();
        self.share_loading = false;
        self.share_error = None;
        self.share_searched = false;
        self.share_open_url = None;
        self.share_files.clear();
        self.share_files_loading = false;
        self.share_files_error = None;
        self.share_play_pending = false;
        self.share_generation = self.share_generation.wrapping_add(1);
        self.share_files_generation = self.share_files_generation.wrapping_add(1);
        self.selected = Some(item.clone());
        self.page = Page::Detail;
        self.notice = None;
        self.load_detail_and_sources(item, cx);
        cx.notify();
    }

    fn loaded_item_title(&self, id: &str) -> Option<String> {
        self.movies
            .iter()
            .chain(self.series.iter())
            .chain(self.search_results.iter())
            .find(|item| item.id.eq_ignore_ascii_case(id))
            .map(|item| {
                if !item.title.trim().is_empty() {
                    item.title.clone()
                } else {
                    item.original_title.clone()
                }
            })
            .filter(|title| !title.trim().is_empty())
    }

    fn favorite_for_item(&self, item: &MediaItem) -> Option<String> {
        for id in &self.store.state.favorites {
            if id.eq_ignore_ascii_case(&item.id)
                || (!item.imdb_id.trim().is_empty() && id.eq_ignore_ascii_case(item.imdb_id.trim()))
            {
                return Some(id.clone());
            }
        }
        // Legacy favorites may still use a tmdb id while an enriched detail
        // page has switched to its tt id. Match by stored/loaded title too.
        let title = if !item.title.trim().is_empty() {
            item.title.trim()
        } else {
            item.original_title.trim()
        };
        if !title.is_empty() {
            for id in &self.store.state.favorites {
                let stored_title = self
                    .store
                    .state
                    .favorite_titles
                    .get(id)
                    .map(String::as_str)
                    .unwrap_or("")
                    .trim();
                let loaded_title = self.loaded_item_title(id).unwrap_or_default();
                if stored_title.eq_ignore_ascii_case(title)
                    || loaded_title.trim().eq_ignore_ascii_case(title)
                {
                    return Some(id.clone());
                }
            }
        }
        None
    }

    fn saved_title_refreshing_placeholder(&self) -> String {
        if self.saved_title_pending > 0 {
            "正在识别影片名…".to_string()
        } else {
            "未命名影片（点击识别）".to_string()
        }
    }

    /// Resolve human-readable titles for legacy Favorites/History ids such as
    /// `tmdb:771`, old catalogue slugs and `local:<filename>`.
    fn refresh_saved_titles(&mut self, cx: &mut Context<Self>) {
        let mut pending: Vec<(String, String)> = Vec::new();
        let mut changed = false;
        let favorite_ids = self.store.state.favorites.clone();
        for id in favorite_ids {
            if self
                .store
                .state
                .favorite_titles
                .get(&id)
                .is_some_and(|title| !title.trim().is_empty())
            {
                continue;
            }
            if let Some(title) = self.loaded_item_title(&id) {
                self.store.state.favorite_titles.insert(id, title);
                changed = true;
            } else {
                pending.push((id.clone(), tmdb::saved_title_hint(&id)));
            }
        }
        let history_len = self.store.state.history.len();
        for index in 0..history_len {
            if !self.store.state.history[index].title.trim().is_empty() {
                continue;
            }
            let id = self.store.state.history[index].media_id.clone();
            if let Some(title) = self.loaded_item_title(&id) {
                self.store.state.history[index].title = title;
                changed = true;
            } else if let Some(title) = self
                .store
                .state
                .favorite_titles
                .get(&id)
                .filter(|title| !title.trim().is_empty())
                .cloned()
            {
                self.store.state.history[index].title = title;
                changed = true;
            } else {
                pending.push((id.clone(), tmdb::saved_title_hint(&id)));
            }
        }
        if changed {
            if let Err(error) = self.store.save() {
                self.notice = Some(format!("保存影片名失败：{error}"));
            }
        }
        let mut unique = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for entry in pending {
            let key = entry.0.to_ascii_lowercase();
            if seen.insert(key.clone()) && self.saved_title_attempted.insert(key) {
                unique.push(entry);
            }
        }
        if unique.is_empty() {
            return;
        }
        self.saved_title_pending = self.saved_title_pending.saturating_add(unique.len());
        cx.notify();
        for (id, hint) in unique {
            let id_for_task = id.clone();
            let task = cx.background_spawn(async move {
                let client = tmdb::http_client()?;
                tmdb::resolve_saved_item(
                    &client,
                    &id_for_task,
                    if hint.is_empty() { None } else { Some(hint.as_str()) },
                )
            });
            let id_for_ui = id;
            cx.spawn(async move |this, cx| {
                let result = task.await;
                let _ = this.update(cx, |this, cx| {
                    this.saved_title_pending = this.saved_title_pending.saturating_sub(1);
                    if let Ok(item) = result {
                        let title = if !item.title.trim().is_empty() {
                            item.title
                        } else {
                            item.original_title
                        };
                        if !title.trim().is_empty() {
                            let mut changed = false;
                            if this
                                .store
                                .state
                                .favorites
                                .iter()
                                .any(|favorite| favorite.eq_ignore_ascii_case(&id_for_ui))
                            {
                                this.store
                                    .state
                                    .favorite_titles
                                    .insert(id_for_ui.clone(), title.clone());
                                changed = true;
                            }
                            for record in &mut this.store.state.history {
                                if record.media_id.eq_ignore_ascii_case(&id_for_ui)
                                    && record.title.trim().is_empty()
                                {
                                    record.title = title.clone();
                                    changed = true;
                                }
                            }
                            if changed {
                                if let Err(error) = this.store.save() {
                                    this.notice = Some(format!("保存影片名失败：{error}"));
                                }
                            }
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn open_saved_item(&mut self, id: &str, title_hint: Option<&str>, cx: &mut Context<Self>) {
        if let Some(item) = self
            .movies
            .iter()
            .chain(self.series.iter())
            .chain(self.search_results.iter())
            .find(|item| item.id.eq_ignore_ascii_case(id))
            .cloned()
        {
            self.show_detail_item(item, cx);
            return;
        }
        let id_owned = id.to_string();
        let hint_owned = title_hint.map(str::to_string);
        self.notice = Some("正在识别影片并打开…".to_string());
        cx.notify();
        let task = cx.background_spawn(async move {
            let client = tmdb::http_client()?;
            tmdb::resolve_saved_item(&client, &id_owned, hint_owned.as_deref())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(item) => {
                        this.notice = None;
                        this.show_detail_item(item, cx);
                    }
                    Err(error) => {
                        this.notice = Some(format!("无法打开这部影片：{error:#}"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn resume_history(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(record) = self.store.state.history.get(index).cloned() else {
            return;
        };
        let title_hint = if !record.title.trim().is_empty() {
            record.title.clone()
        } else {
            self.loaded_item_title(&record.media_id).unwrap_or_default()
        };
        let item = self
            .movies
            .iter()
            .chain(self.series.iter())
            .chain(self.search_results.iter())
            .find(|item| item.id.eq_ignore_ascii_case(&record.media_id))
            .cloned()
            .unwrap_or_else(|| MediaItem {
                id: record.media_id.clone(),
                imdb_id: if record.media_id.to_ascii_lowercase().starts_with("tt") {
                    record.media_id.clone()
                } else {
                    String::new()
                },
                title: title_hint.clone(),
                kind: if record.season > 0 || record.episode > 0 {
                    "series".to_string()
                } else {
                    "movie".to_string()
                },
                ..Default::default()
            });
        self.detail_season = record.season;
        self.detail_episode = record.episode;
        self.selected = Some(item);
        self.player = None;
        self.magnet = None;
        self.cloud_proxy = None;
        self.player_error = None;

        let source = record.source_id.trim().to_string();
        if let Some(payload) = source.strip_prefix("novaplay:").or_else(|| source.strip_prefix("cloudtv:")) {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(payload) {
                match value.get("kind").and_then(|kind| kind.as_str()).unwrap_or("") {
                    "file" => {
                        let path = value.get("path").and_then(|path| path.as_str()).unwrap_or("");
                        if path.is_empty() || !Path::new(path).is_file() {
                            self.notice = Some("这条历史对应的本地文件已不存在。".to_string());
                            cx.notify();
                            return;
                        }
                        self.pending_resume_position = Some(record.position_seconds);
                        self.start_player(window, path, &title_hint, cx);
                        return;
                    }
                    "own" => {
                        self.resume_own_history(record, value, window, cx);
                        return;
                    }
                    "share" => {
                        self.resume_share_history(record, value, window, cx);
                        return;
                    }
                    "magnet" => {
                        self.resume_magnet_history(record, value, window, cx);
                        return;
                    }
                    _ => {}
                }
            }
        }
        if source.starts_with("quark-") || source.starts_with("baidu-") {
            self.resume_legacy_cloud_history(record, window, cx);
            return;
        }
        self.resume_missing_source_history(record, window, cx);
    }

    fn resume_missing_source_history(
        &mut self,
        record: HistoryRecord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.selected.clone() else {
            return;
        };
        let (season, episode) = if item.is_series() {
            (self.detail_season, self.detail_episode)
        } else {
            (0, 0)
        };
        let settings = self.store.state.settings.clone();
        self.page = Page::Detail;
        self.detail_loading = true;
        self.sources.clear();
        self.sources_error = None;
        self.sources_loading = true;
        self.sources_generation = self.sources_generation.wrapping_add(1);
        let generation = self.sources_generation;
        let position = record.position_seconds;
        self.notice = Some(
            "这条旧历史没有保存片源，正在自动查找可续播的磁力片源…".to_string(),
        );
        cx.notify();
        let task = cx.background_spawn(async move {
            let client = tmdb::http_client()?;
            sources::search(&client, &item, season, episode, &settings)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if generation != this.sources_generation {
                    return;
                }
                this.detail_loading = false;
                this.sources_loading = false;
                match result {
                    Ok(candidates) => {
                        let magnet_index = candidates
                            .iter()
                            .position(|candidate| !candidate.magnet_uri.trim().is_empty());
                        this.sources = candidates;
                        if let Some(index) = magnet_index {
                            this.notice = None;
                            this.start_magnet_playback(window, index, cx);
                            // start_magnet_playback resets the override for a
                            // normal click; re-arm it for this resume flow.
                            this.pending_resume_position = Some(position);
                        } else {
                            this.notice = Some(
                                "没有找到可自动续播的磁力片源，请在详情页手动选择。"
                                    .to_string(),
                            );
                        }
                    }
                    Err(error) => {
                        this.sources.clear();
                        this.sources_error = Some(format!("自动查找片源失败：{error:#}"));
                        this.notice = Some(
                            "自动查找片源失败，请在详情页手动选择片源。".to_string(),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn resume_own_history(
        &mut self,
        record: HistoryRecord,
        value: serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let provider = value
            .get("provider")
            .and_then(|value| value.as_str())
            .unwrap_or("quark")
            .to_string();
        let fid = value.get("fid").and_then(|value| value.as_str()).unwrap_or("").to_string();
        let path = value.get("path").and_then(|value| value.as_str()).unwrap_or("").to_string();
        let name = value.get("name").and_then(|value| value.as_str()).unwrap_or("").to_string();
        let session = if provider == "baidu" {
            self.baidu_session.clone()
        } else {
            self.cloud_session.clone()
        };
        let Some(session) = session else {
            self.notice = Some("网盘登录会话已失效，已打开详情，请重新选择片源。".to_string());
            cx.notify();
            return;
        };
        if player::find_mpv().is_none() {
            self.notice = Some("找不到 mpv.exe，无法继续播放。".to_string());
            cx.notify();
            return;
        }
        let cookie = session.cookie.clone();
        let cookie_for_player = session.cookie.clone();
        let provider_for_task = provider.clone();
        let fid_for_task = fid.clone();
        let path_for_task = path.clone();
        let task = cx.background_spawn(async move {
            if provider_for_task == "baidu" {
                cloud::baidu_playback_url(&cookie, &path_for_task, &fid)
            } else {
                cloud::quark_download_url(&cookie, &fid_for_task)
            }
        });
        let source_id = record.source_id.clone();
        let source_label = if record.source_label.trim().is_empty() {
            "网盘续播".to_string()
        } else {
            record.source_label.clone()
        };
        let provider_name = if record.provider_name.trim().is_empty() {
            if provider == "baidu" { "百度网盘" } else { "夸克网盘" }.to_string()
        } else {
            record.provider_name.clone()
        };
        let title = if !record.title.trim().is_empty() {
            record.title.clone()
        } else {
            "网盘文件".to_string()
        };
        let file_name = if name.trim().is_empty() { title } else { name };
        let position = record.position_seconds;
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(url) => {
                        let headers: Vec<(String, String)> = if provider == "baidu" {
                            vec![("User-Agent".to_string(), "netdisk".to_string())]
                        } else {
                            cloud::quark_player_headers(&cookie_for_player)
                                .into_iter()
                                .map(|(name, value)| (name.to_string(), value))
                                .collect()
                        };
                        this.pending_history_source_id = Some(source_id.clone());
                        this.pending_resume_position = Some(position);
                        if let Err(error) = this.start_cloud_proxy_playback(
                            window,
                            url,
                            file_name.clone(),
                            headers,
                            &source_label,
                            &provider_name,
                            cx,
                        ) {
                            this.notice = Some(format!("续播失败：{error}"));
                        }
                    }
                    Err(error) => {
                        this.notice = Some(format!("续播失败：{error:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn resume_share_history(
        &mut self,
        record: HistoryRecord,
        value: serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = |key: &str| {
            value
                .get(key)
                .and_then(|value| value.as_str())
                .unwrap_or("")
                .to_string()
        };
        let provider = field("provider");
        let share = CloudShare {
            provider: provider.clone(),
            url: field("url"),
            password: field("password"),
            note: field("note"),
            source: field("source"),
        };
        let file = CloudShareFile {
            name: field("file_name"),
            path: field("file_path"),
            size: value.get("size").and_then(|value| value.as_i64()).unwrap_or(0),
            fid: field("fid"),
            fid_token: field("fid_token"),
            parent_id: field("parent_id"),
        };
        let is_baidu = provider.eq_ignore_ascii_case("baidu");
        let session = if is_baidu {
            self.baidu_session.clone()
        } else {
            self.cloud_session.clone()
        };
        let Some(session) = session else {
            self.notice = Some("网盘登录会话已失效，请重新选择片源。".to_string());
            cx.notify();
            return;
        };
        if player::find_mpv().is_none() {
            self.notice = Some("找不到 mpv.exe，无法继续播放。".to_string());
            cx.notify();
            return;
        }
        let file_name = file.name.clone();
        let cookie = session.cookie.clone();
        let cookie_for_player = session.cookie.clone();
        let task = cx.background_spawn(async move {
            if is_baidu {
                cloud::prepare_baidu_share_playback(&cookie, &share, &file)
            } else {
                cloud::prepare_quark_share_playback(&cookie, &share, &file)
            }
        });
        let source_id = record.source_id.clone();
        let source_label = if record.source_label.trim().is_empty() {
            "云分享续播".to_string()
        } else {
            record.source_label.clone()
        };
        let provider_name = if record.provider_name.trim().is_empty() {
            if is_baidu { "百度网盘" } else { "夸克网盘" }.to_string()
        } else {
            record.provider_name.clone()
        };
        let position = record.position_seconds;
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(url) => {
                        let headers: Vec<(String, String)> = if is_baidu {
                            vec![("User-Agent".to_string(), "netdisk".to_string())]
                        } else {
                            cloud::quark_player_headers(&cookie_for_player)
                                .into_iter()
                                .map(|(name, value)| (name.to_string(), value))
                                .collect()
                        };
                        this.pending_history_source_id = Some(source_id.clone());
                        this.pending_resume_position = Some(position);
                        if let Err(error) = this.start_cloud_proxy_playback(
                            window,
                            url,
                            file_name.clone(),
                            headers,
                            &source_label,
                            &provider_name,
                            cx,
                        ) {
                            this.notice = Some(format!("续播失败：{error}"));
                        }
                    }
                    Err(error) => {
                        this.notice = Some(format!("续播失败：{error:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn resume_magnet_history(
        &mut self,
        record: HistoryRecord,
        value: serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let magnet = value
            .get("magnet")
            .and_then(|value| value.as_str())
            .unwrap_or("")
            .to_string();
        if magnet.trim().is_empty() {
            self.notice = Some("这条历史缺少磁力链接，无法续播。".to_string());
            cx.notify();
            return;
        }
        let file_index = value
            .get("file_index")
            .and_then(|value| value.as_i64())
            .map(|index| index as i32);
        let file_name = value
            .get("file_name")
            .and_then(|value| value.as_str())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or(&record.title)
            .to_string();
        if player::find_mpv().is_none() {
            self.notice = Some("找不到 mpv.exe，无法继续播放。".to_string());
            cx.notify();
            return;
        }
        self.player_title = file_name;
        self.cloud_proxy = None;
        self.pending_history_source_id = Some(record.source_id.clone());
        self.pending_resume_position = Some(record.position_seconds);
        let cache_session = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let cache_root = self
            .store
            .root
            .join("torrent-cache")
            .join(format!("session-{}-{cache_session}", std::process::id()));
        match TorrentPlayback::start(magnet, file_index, cache_root) {
            Ok(playback) => {
                self.magnet = Some(playback);
                self.page = Page::Player;
                self.spawn_magnet_ticker(window, cx);
            }
            Err(error) => {
                self.player_error = Some(format!("续播启动磁力失败：{error:#}"));
                self.page = Page::Player;
            }
        }
        cx.notify();
    }

    fn resume_legacy_cloud_history(
        &mut self,
        record: HistoryRecord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = record.source_id.trim().to_string();
        let (provider, file_id) = if let Some(id) = source.strip_prefix("quark-") {
            ("quark", id.to_string())
        } else if let Some(id) = source.strip_prefix("baidu-") {
            ("baidu", id.to_string())
        } else {
            return;
        };
        let is_baidu = provider == "baidu";
        let session = if is_baidu {
            self.baidu_session.clone()
        } else {
            self.cloud_session.clone()
        };
        let Some(session) = session else {
            self.notice = Some("网盘登录会话已失效，请重新选择片源。".to_string());
            cx.notify();
            return;
        };
        if player::find_mpv().is_none() {
            self.notice = Some("找不到 mpv.exe，无法继续播放。".to_string());
            cx.notify();
            return;
        }
        let cookie = session.cookie.clone();
        let cookie_for_player = session.cookie.clone();
        let title = if record.title.trim().is_empty() {
            "网盘文件".to_string()
        } else {
            record.title.clone()
        };
        let task = cx.background_spawn(async move {
            if is_baidu {
                let files = cloud::list_baidu_folder(&cookie, "/CloudTV")?;
                let file = files
                    .into_iter()
                    .find(|file| file.fid == file_id)
                    .ok_or_else(|| anyhow::anyhow!("在百度网盘转存目录中找不到这条历史文件"))?;
                let url = cloud::baidu_playback_url(&cookie, &file.path, &file.fid)?;
                Ok::<_, anyhow::Error>((url, file.name))
            } else {
                let url = cloud::quark_download_url(&cookie, &file_id)?;
                Ok((url, title))
            }
        });
        let source_label = if record.source_label.trim().is_empty() {
            "网盘续播".to_string()
        } else {
            record.source_label.clone()
        };
        let provider_name = if record.provider_name.trim().is_empty() {
            if is_baidu { "百度网盘" } else { "夸克网盘" }.to_string()
        } else {
            record.provider_name.clone()
        };
        let position = record.position_seconds;
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok((url, file_name)) => {
                        let headers: Vec<(String, String)> = if is_baidu {
                            vec![("User-Agent".to_string(), "netdisk".to_string())]
                        } else {
                            cloud::quark_player_headers(&cookie_for_player)
                                .into_iter()
                                .map(|(name, value)| (name.to_string(), value))
                                .collect()
                        };
                        this.pending_history_source_id = Some(source.clone());
                        this.pending_resume_position = Some(position);
                        if let Err(error) = this.start_cloud_proxy_playback(
                            window,
                            url,
                            file_name,
                            headers,
                            &source_label,
                            &provider_name,
                            cx,
                        ) {
                            this.notice = Some(format!("续播失败：{error}"));
                        }
                    }
                    Err(error) => {
                        this.notice = Some(format!("续播失败：{error:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_detail_and_sources(&mut self, item: MediaItem, cx: &mut Context<Self>) {
        self.detail_loading = true;
        self.sources.clear();
        self.sources_error = None;
        self.sources_loading = false;
        self.sources_generation = self.sources_generation.wrapping_add(1);
        let base_id = item.id.clone();
        cx.notify();
        let task = cx.background_spawn(async move {
            let client = tmdb::http_client()?;
            tmdb::fetch_details(&client, &item)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                let same = this
                    .selected
                    .as_ref()
                    .is_some_and(|selected| selected.id.eq_ignore_ascii_case(&base_id));
                if !same {
                    return;
                }
                this.detail_loading = false;
                match result {
                    Ok(details) => {
                        this.share_keyword = if !details.title.trim().is_empty() {
                            details.title.clone()
                        } else {
                            details.original_title.clone()
                        };
                        this.selected = Some(details);
                        this.load_sources(cx);
                    }
                    Err(error) => {
                        this.notice = Some(format!("影片详情补全失败，直接查询原片源：{error:#}"));
                        this.load_sources(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_sources(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.selected.clone() else {
            return;
        };
        let (season, episode) = if item.is_series() { (1, 1) } else { (0, 0) };
        self.detail_season = season;
        self.detail_episode = episode;
        self.sources.clear();
        self.sources_error = None;
        self.sources_loading = true;
        self.sources_generation = self.sources_generation.wrapping_add(1);
        let generation = self.sources_generation;
        let settings = self.store.state.settings.clone();
        cx.notify();

        let task = cx.background_spawn(async move {
            let client = tmdb::http_client()?;
            sources::search(&client, &item, season, episode, &settings)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if generation != this.sources_generation {
                    return;
                }
                this.sources_loading = false;
                match result {
                    Ok(candidates) => {
                        this.sources = candidates;
                        this.sources_error = None;
                    }
                    Err(error) => {
                        this.sources.clear();
                        this.sources_error = Some(format!("{error:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn on_toggle_fullscreen(
        &mut self,
        _: &ToggleFullscreen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page != Page::Player || self.player.is_none() {
            return;
        }
        if self.is_fullscreen {
            self.set_player_mode(PlayerMode::Default, window, cx);
        } else {
            self.set_player_mode(PlayerMode::Fullscreen, window, cx);
        }
    }

    fn on_escape_player(
        &mut self,
        _: &EscapePlayer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page != Page::Player {
            return;
        }
        if self.current_player_mode() == PlayerMode::Default {
            self.stop_player(cx);
        } else {
            self.set_player_mode(PlayerMode::Default, window, cx);
        }
    }

    fn current_player_mode(&self) -> PlayerMode {
        if self.is_fullscreen {
            PlayerMode::Fullscreen
        } else if self.floating_mode {
            PlayerMode::Floating
        } else if self.theater_mode {
            PlayerMode::Wide
        } else {
            PlayerMode::Default
        }
    }

    fn tick_player_controls_visibility(&mut self) {
        if self.page != Page::Player || self.current_player_mode() == PlayerMode::Default {
            self.controls_visible = true;
            self.controls_hide_deadline = None;
            self.controls_last_cursor = None;
            return;
        }
        let mut point = WinPoint::default();
        if unsafe { GetCursorPos(&mut point) } != 0 {
            let cursor = (point.x, point.y);
            if self.controls_last_cursor != Some(cursor) {
                self.controls_last_cursor = Some(cursor);
                self.controls_visible = true;
                self.controls_hide_deadline = Some(
                    std::time::Instant::now() + std::time::Duration::from_millis(2600),
                );
            }
        }
        if self
            .controls_hide_deadline
            .is_some_and(|deadline| std::time::Instant::now() >= deadline)
        {
            self.controls_visible = false;
            self.controls_hide_deadline = None;
        }
    }

    fn set_player_mode(
        &mut self,
        mode: PlayerMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page != Page::Player || self.player.is_none() {
            return;
        }
        if self.current_player_mode() == mode {
            return;
        }
        if self.is_fullscreen && mode != PlayerMode::Fullscreen {
            window.toggle_fullscreen();
            self.is_fullscreen = false;
        }
        if self.floating_mode && mode != PlayerMode::Floating {
            self.restore_floating_window(window);
        }
        self.theater_mode = false;
        match mode {
            PlayerMode::Default => {}
            PlayerMode::Wide => {
                self.theater_mode = true;
            }
            PlayerMode::Fullscreen => {
                if !self.is_fullscreen {
                    window.toggle_fullscreen();
                    self.is_fullscreen = true;
                }
            }
            PlayerMode::Floating => {
                self.enter_floating_window(window);
            }
        }
        self.controls_visible = true;
        self.controls_last_cursor = None;
        if mode == PlayerMode::Default {
            self.controls_hide_deadline = None;
        } else {
            self.controls_hide_deadline = Some(
                std::time::Instant::now() + std::time::Duration::from_millis(2600),
            );
        }
        cx.notify();
    }

    fn enter_floating_window(&mut self, window: &mut Window) {
        let Some(hwnd) = window_hwnd(window) else {
            self.notice = Some("无法获取窗口句柄，不能进入悬浮窗。".to_string());
            return;
        };
        let mut saved_rect = WinRect::default();
        unsafe {
            let zoomed = IsZoomed(hwnd) != 0;
            if zoomed {
                ShowWindow(hwnd, SW_RESTORE);
            }
            if GetWindowRect(hwnd, &mut saved_rect) == 0 {
                return;
            }
        }
        self.floating_restore = Some((saved_rect.left, saved_rect.top));
        window.resize(size(px(520.), px(430.)));
        unsafe {
            let mut rect = WinRect::default();
            if GetWindowRect(hwnd, &mut rect) == 0 {
                return;
            }
            let screen_w = GetSystemMetrics(0).max(800);
            let screen_h = GetSystemMetrics(1).max(600);
            let width = rect.right - rect.left;
            let height = rect.bottom - rect.top;
            let x = (screen_w - width - 24).max(0);
            let y = (screen_h - height - 64).max(0);
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_SHOWWINDOW,
            );
        }
        self.floating_mode = true;
        self.theater_mode = false;
    }

    fn restore_floating_window(&mut self, window: &mut Window) {
        if let Some((left, top)) = self.floating_restore.take() {
            // Keep the restore predictable across DPI-scaled / maximized
            // windows: return to the standard 1080x700 player window size
            // anchored at the pre-floating screen origin.
            window.resize(size(px(1080.), px(700.)));
            if let Some(hwnd) = window_hwnd(window) {
                unsafe {
                    SetWindowPos(
                        hwnd,
                        HWND_NOTOPMOST,
                        left,
                        top,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                }
            }
        }
        self.floating_mode = false;
    }

    fn on_toggle_play(&mut self, _: &TogglePlay, _window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Player {
            return;
        }
        if let Some(player) = &self.player {
            player.toggle_pause();
        }
        cx.notify();
    }

    fn on_seek_relative_key(
        &mut self,
        delta: f64,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page != Page::Player {
            return;
        }
        if let Some(player) = &self.player {
            player.seek_relative(delta);
        }
        cx.notify();
    }

    fn on_seek_back(&mut self, _: &SeekBack, window: &mut Window, cx: &mut Context<Self>) {
        self.on_seek_relative_key(-10.0, window, cx);
    }

    fn on_seek_forward(&mut self, _: &SeekForward, window: &mut Window, cx: &mut Context<Self>) {
        self.on_seek_relative_key(10.0, window, cx);
    }

    fn clear_cache(&mut self, cx: &mut Context<Self>) {
        if self.magnet.is_some() {
            self.cache_status = Some("磁力播放进行中，先退出播放再清理磁力缓存。".to_string());
            cx.notify();
            return;
        }
        let report = cache::cleanup_manual(&self.store.root);
        self.poster_paths.clear();
        self.cache_usage = cache::usage(&self.store.root);
        self.cache_status = Some(format!(
            "已清理 {}（{} 个文件）；剩余缓存 {}。",
            cache::format_bytes(report.bytes_freed),
            report.files_removed,
            cache::format_bytes(self.cache_usage.total())
        ));
        cx.notify();
    }

    fn active_cloud_session(&self) -> Option<&CloudSession> {
        match self.cloud_provider {
            CloudProvider::Quark => self.cloud_session.as_ref(),
            CloudProvider::Baidu => self.baidu_session.as_ref(),
        }
    }

    fn switch_cloud_provider(&mut self, provider: CloudProvider, cx: &mut Context<Self>) {
        if self.cloud_provider == provider {
            return;
        }
        self.cloud_provider = provider;
        self.cloud_files.clear();
        self.cloud_loading = false;
        self.cloud_error = None;
        self.cloud_generation = self.cloud_generation.wrapping_add(1);
        self.cloud_stack = vec![(
            provider.root_id().to_string(),
            "根目录".to_string(),
        )];
        if self.active_cloud_session().is_some() {
            self.load_cloud_folder(cx);
        } else {
            cx.notify();
        }
    }

    fn reload_cloud_sessions(&mut self, cx: &mut Context<Self>) {
        self.cloud_session = cloud::load_session(&self.store.root, "quark");
        self.baidu_session = cloud::load_session(&self.store.root, "baidu");
        self.cloud_files.clear();
        self.cloud_loading = false;
        self.cloud_error = None;
        self.cloud_generation = self.cloud_generation.wrapping_add(1);
        if self.active_cloud_session().is_some() {
            self.load_cloud_folder(cx);
        } else {
            cx.notify();
        }
    }

    fn open_cloud_login(&mut self, provider: CloudProvider, cx: &mut Context<Self>) {
        match login::spawn_provider_login(provider.key(), self.store.root.clone()) {
            Ok(()) => {
                self.notice = Some(format!(
                    "已打开{}登录窗口。登录完成后关闭窗口，回到这里点「刷新会话」。",
                    provider.label()
                ));
            }
            Err(error) => {
                self.notice = Some(format!("打开{}登录窗口失败：{error:#}", provider.label()));
            }
        }
        cx.notify();
    }

    fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        if page != Page::Player {
            if self.player.is_some() {
                self.save_player_progress(0.5);
            }
            self.player = None;
            self.magnet = None;
            self.cloud_proxy = None;
        }
        self.page = page;
        self.notice = None;
        if page == Page::Settings {
            self.cache_usage = cache::usage(&self.store.root);
        }
        if page == Page::Favorites || page == Page::History {
            self.refresh_saved_titles(cx);
        }
        if page == Page::Cloud {
            self.cloud_session = cloud::load_session(&self.store.root, "quark");
            self.baidu_session = cloud::load_session(&self.store.root, "baidu");
        }
        if page == Page::Cloud
            && self.active_cloud_session().is_some()
            && self.cloud_files.is_empty()
            && !self.cloud_loading
        {
            self.load_cloud_folder(cx);
        }
        cx.notify();
    }

    fn load_cloud_folder(&mut self, cx: &mut Context<Self>) {
        let provider = self.cloud_provider;
        let Some(session) = self.active_cloud_session().cloned() else {
            self.cloud_files.clear();
            cx.notify();
            return;
        };
        let parent_id = self
            .cloud_stack
            .last()
            .map(|(id, _)| id.clone())
            .unwrap_or_else(|| provider.root_id().to_string());
        self.cloud_loading = true;
        self.cloud_error = None;
        self.cloud_generation = self.cloud_generation.wrapping_add(1);
        let generation = self.cloud_generation;
        cx.notify();

        let task = cx.background_spawn(async move {
            match provider {
                CloudProvider::Quark => cloud::list_quark_folder(&session.cookie, &parent_id),
                CloudProvider::Baidu => cloud::list_baidu_folder(&session.cookie, &parent_id),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if generation != this.cloud_generation {
                    return;
                }
                this.cloud_loading = false;
                match result {
                    Ok(files) => {
                        this.cloud_files = files;
                        this.cloud_error = None;
                    }
                    Err(error) => {
                        this.cloud_files.clear();
                        this.cloud_error = Some(format!("{error:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_cloud_folder(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(file) = self.cloud_files.get(index).cloned() else {
            return;
        };
        if !file.is_folder {
            return;
        }
        let next_id = match self.cloud_provider {
            CloudProvider::Quark => file.fid.clone(),
            CloudProvider::Baidu => file.path.clone(),
        };
        if next_id.is_empty() {
            return;
        }
        self.cloud_stack.push((next_id, file.name));
        self.cloud_files.clear();
        self.load_cloud_folder(cx);
    }

    fn cloud_go_up(&mut self, cx: &mut Context<Self>) {
        if self.cloud_stack.len() > 1 {
            self.cloud_stack.pop();
            self.cloud_files.clear();
            self.load_cloud_folder(cx);
        }
    }

    fn play_cloud_file(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(file) = self.cloud_files.get(index).cloned() else {
            return;
        };
        if file.is_folder {
            self.open_cloud_folder(index, cx);
            return;
        }
        let provider = self.cloud_provider;
        let Some(session) = self.active_cloud_session().cloned() else {
            self.cloud_error = Some(format!(
                "请先登录{}（尚未检测到本机会话）。",
                provider.label()
            ));
            cx.notify();
            return;
        };
        if player::find_mpv().is_none() {
            self.cloud_error = Some("找不到 mpv.exe，无法播放网盘文件。".to_string());
            cx.notify();
            return;
        }

        self.cloud_error = None;
        self.notice = Some(format!("正在获取{}播放地址：{}", provider.label(), file.name));
        cx.notify();
        let file_id = file.fid.clone();
        let file_name = file.name.clone();
        let file_path = file.path.clone();
        let cookie_for_task = session.cookie.clone();
        let cookie_for_player = session.cookie.clone();
        let history_source = history_source_json(serde_json::json!({
            "kind": "own",
            "provider": provider.key(),
            "fid": file_id.clone(),
            "path": file_path.clone(),
            "name": file_name.clone(),
        }));
        let task = cx.background_spawn(async move {
            match provider {
                CloudProvider::Quark => cloud::quark_download_url(&cookie_for_task, &file_id),
                CloudProvider::Baidu => {
                    cloud::baidu_playback_url(&cookie_for_task, &file_path, &file_id)
                }
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.notice = None;
                match result {
                    Ok(url) => match player::find_mpv() {
                        Some(mpv) => {
                            let headers: Vec<(String, String)> = match provider {
                                CloudProvider::Quark => cloud::quark_player_headers(&cookie_for_player)
                                    .into_iter()
                                    .map(|(name, value)| (name.to_string(), value))
                                    .collect(),
                                CloudProvider::Baidu => {
                                    vec![("User-Agent".to_string(), "netdisk".to_string())]
                                }
                            };
                            match LocalCloudStream::start(url, headers) {
                                Ok(proxy) => {
                                    let local_url = proxy.url().to_string();
                                    match PlayerHandle::new(
                                        window,
                                        &mpv,
                                        &local_url,
                                        &file_name,
                                    ) {
                                        Ok(handle) => {
                                            this.cloud_proxy = Some(proxy);
                                            this.player = Some(handle);
                                            this.magnet = None;
                                            this.player_title = file_name.clone();
                                            this.player_error = None;
                                            this.page = Page::Player;
                                            this.pending_history_source_id = Some(history_source.clone());
                                            this.pending_resume_position = None;
                                            this.begin_playback(
                                                match provider {
                                                    CloudProvider::Quark => "夸克网盘自有文件",
                                                    CloudProvider::Baidu => "百度网盘自有文件",
                                                },
                                                provider.label(),
                                                cx,
                                            );
                                            window.focus(&this.focus_handle, cx);
                                            this.spawn_player_ticker(cx);
                                        }
                                        Err(error) => {
                                            this.cloud_error = Some(format!(
                                                "启动 mpv 播放云盘文件失败：{error:#}"
                                            ));
                                        }
                                    }
                                }
                                Err(error) => {
                                    this.cloud_error = Some(format!(
                                        "启动本地云盘 Range 代理失败：{error:#}"
                                    ));
                                }
                            }
                        }
                        None => {
                            this.cloud_error =
                                Some("找不到 mpv.exe，无法播放网盘文件。".to_string());
                        }
                    },
                    Err(error) => {
                        this.cloud_error = Some(format!(
                            "获取{}播放地址失败：{error:#}",
                            provider.label()
                        ));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_subtitles(&mut self, auto: bool, cx: &mut Context<Self>) {
        let Some(item) = self.selected.clone() else {
            self.subtitle_error = Some("当前播放没有关联的影片信息，无法搜索在线字幕。".to_string());
            cx.notify();
            return;
        };
        if !item.imdb_id.trim().to_ascii_lowercase().starts_with("tt") {
            self.subtitle_error = Some("当前影片缺少 IMDb ID，无法搜索在线字幕。".to_string());
            cx.notify();
            return;
        };
        let season = self.playback_season;
        let episode = self.playback_episode;
        let player_file_name = self.player_title.clone();
        let extra_titles = vec![item.title.clone(), item.original_title.clone()];
        self.subtitle_generation = self.subtitle_generation.wrapping_add(1);
        let generation = self.subtitle_generation;
        self.subtitle_loading = true;
        self.subtitle_error = None;
        self.subtitle_message = None;
        cx.notify();
        let task = cx.background_spawn(async move {
            let mut results = subtitles::search(&item, season, episode)?;
            subtitles::rank_subtitles(
                &mut results,
                &player_file_name,
                &extra_titles,
                season,
                episode,
            );
            Ok::<_, anyhow::Error>(results)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if generation != this.subtitle_generation {
                    return;
                }
                this.subtitle_loading = false;
                match result {
                    Ok(results) => {
                        let auto_index = if auto && this.store.state.settings.auto_align_subtitles {
                            results
                                .iter()
                                .position(|subtitle| subtitle.language_label() == "中文")
                                .or_else(|| {
                                    results
                                        .iter()
                                        .position(|subtitle| subtitle.language_label() == "English")
                                })
                        } else {
                            None
                        };
                        this.subtitle_page = 0;
                        this.subtitle_results = results;
                        this.subtitle_error = None;
                        if let Some(index) = auto_index {
                            this.apply_subtitle(index, cx);
                        }
                    }
                    Err(error) => {
                        this.subtitle_results.clear();
                        this.subtitle_error = Some(format!("字幕搜索失败：{error:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_subtitle(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(subtitle) = self.subtitle_results.get(index).cloned() else {
            return;
        };
        let data_root = self.store.root.clone();
        let generation = self.subtitle_generation;
        let subtitle_display = subtitle.display_text();
        self.subtitle_error = None;
        self.subtitle_message = Some(format!("正在下载字幕：{subtitle_display}"));
        cx.notify();
        let task = cx.background_spawn(async move { subtitles::download(&subtitle, &data_root) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if generation != this.subtitle_generation {
                    return;
                }
                match result {
                    Ok(path) => {
                        if let Some(player) = &this.player {
                            player.add_subtitle(&path);
                            this.subtitle_message = Some(format!("已加载字幕：{subtitle_display}"));
                            this.subtitle_error = None;
                        } else {
                            this.subtitle_message = None;
                            this.subtitle_error = Some("字幕已下载，但播放器已关闭。".to_string());
                        }
                    }
                    Err(error) => {
                        this.subtitle_message = None;
                        this.subtitle_error = Some(format!("下载字幕失败：{error:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn adjust_subtitle_delay(&mut self, delta: f64, cx: &mut Context<Self>) {
        self.subtitle_delay = ((self.subtitle_delay + delta) * 10.0).round() / 10.0;
        if let Some(player) = &self.player {
            player.set_subtitle_delay(self.subtitle_delay);
        }
        cx.notify();
    }

    fn begin_playback(
        &mut self,
        source_label: &str,
        provider_name: &str,
        cx: &mut Context<Self>,
    ) {
        let media_id = if let Some(item) = &self.selected {
            item.id.clone()
        } else {
            format!("local:{}", self.player_title)
        };
        let (season, episode) = match &self.selected {
            Some(item) if item.is_series() => (self.detail_season, self.detail_episode),
            _ => (0, 0),
        };
        self.playback_media_id = media_id.clone();
        self.playback_season = season;
        self.playback_episode = episode;
        self.last_saved_position = 0.0;
        let resume = self
            .pending_resume_position
            .take()
            .filter(|position| *position > 0.0)
            .map(|position| (position, 0.0))
            .or_else(|| {
                self.store
                    .state
                    .history
                    .iter()
                    .find(|record| {
                        record.media_id.eq_ignore_ascii_case(&media_id)
                            && record.season == season
                            && record.episode == episode
                    })
                    .map(|record| (record.position_seconds, record.duration_seconds))
                    .filter(|(position, duration)| {
                        *position >= 5.0 && (*duration <= 0.0 || *position < *duration * 0.95)
                    })
            });
        self.player_resumed_from = resume.map(|(position, _)| position);
        let media_title = self
            .selected
            .as_ref()
            .map(|item| {
                if !item.title.trim().is_empty() {
                    item.title.clone()
                } else {
                    item.original_title.clone()
                }
            })
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_default();
        self.store.record_playback(HistoryRecord {
            media_id,
            title: media_title,
            source_id: self.pending_history_source_id.take().unwrap_or_default(),
            source_label: source_label.to_string(),
            provider_name: provider_name.to_string(),
            season,
            episode,
            position_seconds: 0.0,
            duration_seconds: 0.0,
            ..Default::default()
        });
        if let Some((position, _)) = resume {
            if let Some(player) = &self.player {
                player.seek_absolute(position);
            }
        }
        self.subtitle_generation = self.subtitle_generation.wrapping_add(1);
        self.subtitle_results.clear();
        self.subtitle_page = 0;
        self.subtitle_loading = false;
        self.subtitle_error = None;
        self.subtitle_message = None;
        self.subtitle_delay = 0.0;
        if self
            .selected
            .as_ref()
            .is_some_and(|item| item.imdb_id.trim().to_ascii_lowercase().starts_with("tt"))
        {
            self.load_subtitles(true, cx);
        }
    }

    fn save_player_progress(&mut self, min_delta: f64) {
        if self.playback_media_id.is_empty() {
            return;
        }
        let Some(player) = &self.player else {
            return;
        };
        let status = player.status();
        if status.duration <= 0.0 {
            return;
        }
        if (status.position - self.last_saved_position).abs() < min_delta {
            return;
        }
        self.last_saved_position = status.position;
        let _ = self.store.update_playback_progress(
            &self.playback_media_id,
            self.playback_season,
            self.playback_episode,
            status.position,
            status.duration,
        );
    }

    fn start_player(
        &mut self,
        window: &mut Window,
        media: &str,
        title: &str,
        cx: &mut Context<Self>,
    ) {
        self.player = None;
        self.magnet = None;
        self.cloud_proxy = None;
        self.player_error = None;
        let Some(mpv) = player::find_mpv() else {
            self.player_error = Some(
                "找不到 mpv.exe。开发时可设 NOVAPLAY_MPV 指向 mpv.exe，或把 mpv 放到 %LOCALAPPDATA%\\NovaPlay\\mpv\\mpv.exe。"
                    .to_string(),
            );
            self.page = Page::Player;
            cx.notify();
            return;
        };

        match PlayerHandle::new(window, &mpv, media, title) {
            Ok(handle) => {
                self.player = Some(handle);
                self.player_title = title.to_string();
                self.page = Page::Player;
                self.pending_history_source_id = Some(history_source_json(serde_json::json!({
                    "kind": "file",
                    "path": media,
                })));
                self.begin_playback("本地文件", "本地", cx);
                window.focus(&self.focus_handle, cx);
                self.spawn_player_ticker(cx);
            }
            Err(error) => {
                self.player_error = Some(format!("{error:#}"));
                self.page = Page::Player;
            }
        }
        cx.notify();
    }

    fn spawn_player_ticker(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let alive = this
                    .update(cx, |this, cx| {
                        if this.player.is_some() {
                            this.tick_player_controls_visibility();
                            this.save_player_progress(5.0);
                            cx.notify();
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
            }
        })
        .detach();
    }

    fn stop_player(&mut self, cx: &mut Context<Self>) {
        self.save_player_progress(0.5);
        self.player = None;
        self.magnet = None;
        self.cloud_proxy = None;
        self.player_title.clear();
        self.playback_media_id.clear();
        self.player_resumed_from = None;
        self.page = if self.selected.is_some() {
            Page::Detail
        } else {
            Page::Home
        };
        cx.notify();
    }

    fn toggle_setting(&mut self, key: SettingToggle, cx: &mut Context<Self>) {
        let settings = &mut self.store.state.settings;
        match key {
            SettingToggle::Torrentio => settings.enable_torrentio = !settings.enable_torrentio,
            SettingToggle::Knaben => settings.enable_knaben = !settings.enable_knaben,
            SettingToggle::QuarkShares => {
                settings.search_quark_shares = !settings.search_quark_shares
            }
            SettingToggle::AutoSubtitles => {
                settings.auto_align_subtitles = !settings.auto_align_subtitles
            }
        }
        self.notice = match self.store.save() {
            Ok(()) => Some("设置已保存".to_string()),
            Err(error) => Some(format!("设置保存失败：{error}")),
        };
        cx.notify();
    }

    fn start_magnet_playback(
        &mut self,
        window: &mut Window,
        source_index: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(candidate) = self.sources.get(source_index).cloned() else {
            return;
        };
        if candidate.magnet_uri.trim().is_empty() {
            self.player_error = Some("这个候选没有可用的磁力链接。".to_string());
            self.page = Page::Player;
            cx.notify();
            return;
        }
        if player::find_mpv().is_none() {
            self.player_error = Some("找不到 mpv.exe，无法播放磁力候选。".to_string());
            self.page = Page::Player;
            cx.notify();
            return;
        }

        self.player = None;
        self.magnet = None;
        self.cloud_proxy = None;
        self.player_error = None;
        self.player_title = candidate.file_name.clone();
        self.pending_history_source_id = Some(history_source_json(serde_json::json!({
            "kind": "magnet",
            "magnet": candidate.magnet_uri.clone(),
            "file_index": candidate.file_index,
            "file_name": candidate.file_name.clone(),
        })));
        self.pending_resume_position = None;
        let cache_session = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let cache_root = self
            .store
            .root
            .join("torrent-cache")
            .join(format!("session-{}-{cache_session}", std::process::id()));
        match TorrentPlayback::start(
            candidate.magnet_uri.clone(),
            candidate.file_index,
            cache_root,
        ) {
            Ok(playback) => {
                self.magnet = Some(playback);
                self.page = Page::Player;
                self.spawn_magnet_ticker(window, cx);
            }
            Err(error) => {
                self.player_error = Some(format!("启动磁力播放失败：{error:#}"));
                self.page = Page::Player;
            }
        }
        cx.notify();
    }

    fn spawn_magnet_ticker(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(300))
                    .await;
                let keep = this
                    .update_in(cx, |this, window, cx| {
                        let Some(magnet) = &this.magnet else {
                            return false;
                        };
                        let status = magnet.status();
                        if let Some(error) = status.error.clone() {
                            this.player_error = Some(format!("磁力播放失败：{error}"));
                            this.magnet = None;
                            cx.notify();
                            return this.player.is_some();
                        }

                        if this.player.is_none() {
                            if let Some(url) = status.url.clone() {
                                match player::find_mpv() {
                                    Some(mpv) => {
                                        match PlayerHandle::new(
                                            window,
                                            &mpv,
                                            &url,
                                            &this.player_title,
                                        ) {
                                            Ok(handle) => {
                                                this.player = Some(handle);
                                                this.begin_playback("磁力兜底", "免费磁力", cx);
                                                window.focus(&this.focus_handle, cx);
                                                this.spawn_player_ticker(cx);
                                            }
                                            Err(error) => {
                                                this.player_error = Some(format!(
                                                    "启动 mpv 播放磁力流失败：{error:#}"
                                                ));
                                                this.magnet = None;
                                                cx.notify();
                                                return false;
                                            }
                                        }
                                    }
                                    None => {
                                        this.player_error =
                                            Some("找不到 mpv.exe，无法播放磁力流。".to_string());
                                        this.magnet = None;
                                        cx.notify();
                                        return false;
                                    }
                                }
                            }
                        }

                        cx.notify();
                        this.magnet.is_some() || this.player.is_some()
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let nav = |page: Page, label: &'static str, glyph: &'static str, cx: &mut Context<Self>| {
            let active = self.page == page;
            div()
                .id(SharedString::from(format!("nav-{label}")))
                .h(px(40.))
                .w_full()
                .px_3()
                .rounded_md()
                .flex()
                .items_center()
                .gap_3()
                .cursor_pointer()
                .bg(if active { rgb(ACCENT_BG) } else { rgb(SIDEBAR) })
                .text_color(if active { rgb(TEXT) } else { rgb(MUTED) })
                .hover(|style| style.bg(rgb(PANEL_HOVER)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.go(page, cx)))
                .child(div().w(px(18.)).text_sm().child(glyph))
                .child(div().text_sm().child(label))
        };

        div()
            .w(px(212.))
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(SIDEBAR))
            .border_r_1()
            .border_color(rgb(0x16243a))
            .px_4()
            .pt_6()
            .pb_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_2xl().font_weight(FontWeight::BOLD).text_color(rgb(TEXT)).child("NovaPlay"))
                    .child(div().text_xs().text_color(rgb(FAINT)).child("WINDOWS · GPUI 新分支")),
            )
            .child(div().mt_8().flex().flex_col().gap_1().child(div().px_3().text_xs().text_color(rgb(FAINT)).child("浏览")))
            .child(nav(Page::Home, "发现", "◈", cx))
            .child(nav(Page::Search, "搜索", "⌕", cx))
            .child(nav(Page::Cloud, "网盘", "☁", cx))
            .child(div().mt_5().px_3().text_xs().text_color(rgb(FAINT)).child("我的片库"))
            .child(nav(Page::Favorites, "收藏", "☆", cx))
            .child(nav(Page::History, "历史", "◷", cx))
            .child(div().flex_1())
            .child(nav(Page::Settings, "设置", "⚙", cx))
    }

    fn render_home(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = div().flex().flex_col().gap_4().child(
            div()
                .flex()
                .items_end()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_3xl().font_weight(FontWeight::BOLD).text_color(rgb(TEXT)).child("发现"))
                        .child(div().text_sm().text_color(rgb(MUTED)).child("TMDB 实时片单 · 热门电影 / 热门剧集")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(ACCENT))
                        .px_3()
                        .py_1()
                        .rounded_full()
                        .bg(rgb(ACCENT_BG))
                        .child("网盘 / 直链优先 · 磁力兜底"),
                ),
        );

        if self.loading {
            body = body.child(div().text_sm().text_color(rgb(MUTED)).child("正在加载 TMDB 实时片单…"));
        }
        if let Some(error) = &self.error {
            body = body.child(
                div()
                    .rounded_lg()
                    .bg(rgb(0x32141c))
                    .border_1()
                    .border_color(rgb(0x6b2d3e))
                    .p_3()
                    .text_sm()
                    .text_color(rgb(0xffc0cc))
                    .child(format!("片单加载失败：{error}")),
            );
        }
        if let Some(notice) = &self.notice {
            body = body.child(div().text_sm().text_color(rgb(ACCENT)).child(notice.clone()));
        }

        let active_tab = self.discover_tab.min(1);
        let mut tabs = div().flex().items_center().gap_2();
        for (index, label) in [(0u8, "电影"), (1u8, "剧集")] {
            let active = active_tab == index;
            let count = if index == 0 {
                self.movies.len()
            } else {
                self.series.len()
            };
            tabs = tabs.child(
                div()
                    .id(format!("discover-tab-{index}"))
                    .px_4()
                    .py_2()
                    .rounded_md()
                    .bg(if active { rgb(ACCENT_BG) } else { rgb(PANEL) })
                    .border_1()
                    .border_color(if active { rgb(ACCENT) } else { rgb(0x1c2d48) })
                    .text_sm()
                    .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                    .text_color(if active { rgb(ACCENT) } else { rgb(MUTED) })
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(PANEL_HOVER)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.discover_tab = index;
                        cx.notify();
                    }))
                    .child(format!("{label}  {count}")),
            );
        }
        body = body.child(tabs);
        if active_tab == 0 {
            body = body.child(self.render_cards("热门电影", &self.movies, cx));
        } else {
            body = body.child(self.render_cards("热门剧集", &self.series, cx));
        }
        body
    }

    fn render_cards(&self, heading: &'static str, items: &[MediaItem], cx: &mut Context<Self>) -> impl IntoElement {
        let mut grid = div().flex().flex_wrap().gap_4();
        for item in items.iter().take(18) {
            let id = item.id.clone();
            let accent = 0x1c3350u32.wrapping_add((item.title.len() as u32 * 13) % 0x001a2233);
            let poster = self.poster_paths.get(&item.poster_url).cloned();
            let mut art = div()
                .w_full()
                .h(px(224.))
                .rounded_lg()
                .bg(rgb(accent))
                .border_1()
                .border_color(rgb(0x1c2d48))
                .overflow_hidden();
            if let Some(path) = poster {
                art = art.child(img(path).size_full().object_fit(ObjectFit::Cover));
            } else {
                art = art.flex().items_end().p_3().child(
                    div()
                        .text_xs()
                        .text_color(rgb(ACCENT))
                        .bg(rgb(0x0a1525))
                        .rounded_md()
                        .px_2()
                        .py_1()
                        .child(item.kind_label()),
                );
            }
            grid = grid.child(
                div()
                    .id(SharedString::from(format!("card-{}", item.id)))
                    .w(px(166.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_detail(&id, cx)))
                    .child(art)
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT))
                            .child(item.title.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(item.card_meta()),
                    ),
            );
        }
        if items.is_empty() && !self.loading {
            grid = grid.child(div().text_sm().text_color(rgb(MUTED)).child("暂无数据"));
        }
        let mut cards = div().flex().flex_col().gap_3();
        if !heading.is_empty() {
            cards = cards.child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child(heading),
            );
        }
        cards.child(grid)
    }

    fn render_detail(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(item) = &self.selected else {
            return div().text_color(rgb(MUTED)).child("没有选中的条目").into_any_element();
        };
        let id = item.id.clone();
        let favorite_title = if !item.title.trim().is_empty() {
            item.title.clone()
        } else {
            item.original_title.clone()
        };
        let favorite_existing = self.favorite_for_item(item);
        let is_favorite = favorite_existing.is_some();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .id("detail-back")
                    .text_sm()
                    .text_color(rgb(ACCENT))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.go(Page::Home, cx)))
                    .child("← 返回发现"),
            )
            .child(div().text_3xl().font_weight(FontWeight::BOLD).text_color(rgb(TEXT)).child(item.title.clone()))
            .child(div().text_sm().text_color(rgb(MUTED)).child(item.meta_line()))
            .child(div().text_sm().text_color(rgb(ACCENT)).child(format!("{} · {}", item.id, if item.is_series() { "剧集" } else { "电影" })))
            .child(div().max_w(px(760.)).text_base().text_color(rgb(TEXT)).child(item.overview.clone()))
            .child(
                div()
                    .rounded_lg()
                    .bg(rgb(PANEL))
                    .border_1()
                    .border_color(rgb(0x1c2d48))
                    .p_4()
                    .text_sm()
                    .text_color(rgb(MUTED))
                    .child("播放优先顺序：夸克网盘自有文件 / 云分享（转存到 TVCloud 后）→ 直链；磁力只作兜底。"),
            )
            .child(if self.detail_loading {
                div()
                    .text_xs()
                    .text_color(rgb(ACCENT))
                    .child("正在补全影片详情（IMDb / 原始标题）并查询片源…")
            } else {
                div()
            })
            .child(self.render_cloud_shares(cx))
            .child(self.render_sources(cx))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        div()
                            .id("detail-fav")
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .bg(rgb(ACCENT_BG))
                            .text_color(rgb(ACCENT))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                let on = if let Some(existing) = favorite_existing.clone() {
                                    this.store.toggle_favorite(&existing);
                                    false
                                } else {
                                    this.store
                                        .toggle_favorite_with_title(&id, &favorite_title)
                                };
                                this.notice = Some(if on { "已收藏".into() } else { "已取消收藏".into() });
                                cx.notify();
                            }))
                            .child(if is_favorite { "★ 已收藏" } else { "☆ 收藏" }),
                    ),
            )
            .into_any_element()
    }

    fn start_cloud_proxy_playback(
        &mut self,
        window: &mut Window,
        url: String,
        file_name: String,
        headers: Vec<(String, String)>,
        source_label: &str,
        provider_name: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let mpv = player::find_mpv().ok_or_else(|| "找不到 mpv.exe".to_string())?;
        let proxy = LocalCloudStream::start(url, headers)
            .map_err(|error| format!("启动本地云盘 Range 代理失败：{error:#}"))?;
        let local_url = proxy.url().to_string();
        let handle = PlayerHandle::new(window, &mpv, &local_url, &file_name)
            .map_err(|error| format!("启动 mpv 播放云盘文件失败：{error:#}"))?;
        self.cloud_proxy = Some(proxy);
        self.player = Some(handle);
        self.magnet = None;
        self.player_title = file_name;
        self.player_error = None;
        self.page = Page::Player;
        self.begin_playback(source_label, provider_name, cx);
        window.focus(&self.focus_handle, cx);
        self.spawn_player_ticker(cx);
        Ok(())
    }

    fn play_share_file(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(file) = self.share_files.get(index).cloned() else {
            return;
        };
        let share = self
            .share_results
            .iter()
            .find(|share| Some(share.url.as_str()) == self.share_open_url.as_deref())
            .cloned();
        let Some(share) = share else {
            self.share_files_error = Some("没有选中的云分享。".to_string());
            cx.notify();
            return;
        };
        let is_baidu = share.provider.eq_ignore_ascii_case("baidu");
        let session = if is_baidu {
            self.baidu_session.clone()
        } else {
            self.cloud_session.clone()
        };
        let Some(session) = session else {
            self.share_files_error = Some(format!(
                "转存和播放需要先登录{}（尚未检测到本机会话）。",
                share.provider
            ));
            cx.notify();
            return;
        };
        if player::find_mpv().is_none() {
            self.share_files_error = Some("找不到 mpv.exe，无法播放云分享文件。".to_string());
            cx.notify();
            return;
        }

        self.share_files_error = None;
        self.share_play_pending = true;
        let files_generation = self.share_files_generation;
        cx.notify();
        let file_name = file.name.clone();
        let cookie_for_task = session.cookie.clone();
        let cookie_for_player = session.cookie.clone();
        let history_source = history_source_json(serde_json::json!({
            "kind": "share",
            "provider": share.provider,
            "url": share.url,
            "password": share.password,
            "note": share.note,
            "source": share.source,
            "file_name": file.name,
            "file_path": file.path,
            "size": file.size,
            "fid": file.fid,
            "fid_token": file.fid_token,
            "parent_id": file.parent_id,
        }));
        let task = cx.background_spawn(async move {
            if is_baidu {
                cloud::prepare_baidu_share_playback(&cookie_for_task, &share, &file)
            } else {
                cloud::prepare_quark_share_playback(&cookie_for_task, &share, &file)
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if files_generation != this.share_files_generation
                    || this.share_open_url.is_none()
                {
                    return;
                }
                this.share_play_pending = false;
                match result {
                    Ok(url) => {
                        let headers: Vec<(String, String)> = if is_baidu {
                            vec![("User-Agent".to_string(), "netdisk".to_string())]
                        } else {
                            cloud::quark_player_headers(&cookie_for_player)
                                .into_iter()
                                .map(|(name, value)| (name.to_string(), value))
                                .collect()
                        };
                        let (source_label, provider_name) = if is_baidu {
                            ("百度云分享", "百度网盘")
                        } else {
                            ("夸克云分享", "夸克云分享")
                        };
                        this.pending_history_source_id = Some(history_source.clone());
                        this.pending_resume_position = None;
                        if let Err(error) = this.start_cloud_proxy_playback(
                            window,
                            url,
                            file_name.clone(),
                            headers,
                            source_label,
                            provider_name,
                            cx,
                        ) {
                            this.share_files_error = Some(error);
                        }
                    }
                    Err(error) => {
                        this.share_files_error = Some(format!("转存/解析云分享文件失败：{error:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_cloud_shares(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut section = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT)).child("云分享 · 夸克 / 百度网盘（优先）"))
            .child(div().text_xs().text_color(rgb(MUTED)).child("先找云分享：夸克匿名解析，百度需登录会话解析；查看视频文件后转存到你的网盘再播放。磁力只作兜底。"));

        section = section.child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .id("shares-search")
                        .px_3()
                        .py_1()
                        .rounded_md()
                        .bg(rgb(ACCENT_BG))
                        .text_xs()
                        .text_color(rgb(ACCENT))
                        .font_weight(FontWeight::SEMIBOLD)
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(0x1c405a)))
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.load_shares(cx)))
                        .child("搜索云分享"),
                )
                .child(div().text_xs().text_color(rgb(MUTED)).child(format!("关键词：{}", self.share_keyword))),
        );

        if self.share_loading {
            section = section.child(div().text_sm().text_color(rgb(MUTED)).child("正在搜索 PanSou 公开云分享…"));
        }
        if let Some(error) = &self.share_error {
            section = section.child(
                div()
                    .rounded_lg()
                    .bg(rgb(0x32141c))
                    .border_1()
                    .border_color(rgb(0x6b2d3e))
                    .p_3()
                    .text_sm()
                    .text_color(rgb(0xffc0cc))
                    .child(format!("云分享搜索失败：{error}")),
            );
        }
        if self.share_searched
            && !self.share_loading
            && self.share_error.is_none()
            && self.share_results.is_empty()
        {
            section = section.child(div().text_sm().text_color(rgb(MUTED)).child("没有找到云分享。"));
        }

        let mut share_rows = div().flex().flex_col().gap_2();
        for (index, share) in self.share_results.iter().enumerate() {
            let password_label = if share.password.trim().is_empty() {
                "无提取码".to_string()
            } else {
                format!("提取码 {}", share.password)
            };
            let raw_note = if share.note.is_empty() {
                share.url.clone()
            } else {
                share.note.clone()
            };
            let note_display = if raw_note.chars().count() > 180 {
                format!("{}…", raw_note.chars().take(180).collect::<String>())
            } else {
                raw_note
            };
            let selected = self
                .share_open_url
                .as_deref()
                .map(|url| url == share.url)
                .unwrap_or(false);
            let provider_label = if share.provider.eq_ignore_ascii_case("baidu") {
                "百度"
            } else {
                "夸克"
            };
            let button_label = if selected && self.share_play_pending {
                "转存中…"
            } else if selected && self.share_files_loading {
                "解析中…"
            } else if selected && self.share_files_error.is_some() {
                "重试"
            } else if selected {
                "收起"
            } else {
                "查看文件"
            };
            let mut card = div()
                .id(SharedString::from(format!("share-{index}")))
                .rounded_lg()
                .bg(rgb(PANEL))
                .border_1()
                .border_color(if selected { rgb(ACCENT) } else { rgb(0x1c2d48) })
                .p_3()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .id(SharedString::from(format!("share-open-row-{index}")))
                                .flex_1()
                                .min_w(px(0.))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.open_share_files(index, cx)
                                }))
                                .child(
                                    div()
                                        .truncate()
                                        .text_sm()
                                        .text_color(rgb(TEXT))
                                        .child(note_display),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .text_color(rgb(MUTED))
                                        .child(format!(
                                            "{} · {password_label} · {} · {}",
                                            provider_label,
                                            if share.source.is_empty() { "未知来源" } else { share.source.as_str() },
                                            share.url
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("share-open-{index}")))
                                .flex_none()
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .bg(if selected { rgb(ACCENT_BG) } else { rgb(PANEL_HOVER) })
                                .text_xs()
                                .text_color(rgb(TEXT))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.open_share_files(index, cx)
                                }))
                                .child(button_label),
                        ),
                );
            if selected {
                let mut files_panel = div()
                    .rounded_md()
                    .bg(rgb(0x0b1627))
                    .border_1()
                    .border_color(rgb(0x1c2d48))
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2();
                if self.share_files_loading {
                    files_panel = files_panel.child(div().text_xs().text_color(rgb(MUTED)).child(format!(
                        "正在解析{provider_label}分享里的视频文件…"
                    )));
                }
                if let Some(error) = &self.share_files_error {
                    files_panel = files_panel.child(
                        div()
                            .rounded_md()
                            .bg(rgb(0x32141c))
                            .p_2()
                            .text_xs()
                            .text_color(rgb(0xffc0cc))
                            .child(format!("云分享文件解析失败：{error}")),
                    );
                }
                if self.share_play_pending {
                    let destination = if share.provider.eq_ignore_ascii_case("baidu") {
                        "百度网盘"
                    } else {
                        "夸克网盘 TVCloud"
                    };
                    files_panel = files_panel.child(div().text_xs().text_color(rgb(ACCENT)).child(format!(
                        "正在转存到你的{destination}（同名同大小文件会复用），并获取播放地址…"
                    )));
                }
                if !self.share_files_loading
                    && self.share_files_error.is_none()
                    && self.share_files.is_empty()
                {
                    files_panel = files_panel.child(div().text_sm().text_color(rgb(MUTED)).child(
                        "这个分享里没有找到大于 5 MB 的视频文件。",
                    ));
                }
                let mut file_rows = div().flex().flex_col().gap_2();
                for (file_index, file) in self.share_files.iter().take(15).enumerate() {
                    let folder = if file.path.is_empty() {
                        "根目录".to_string()
                    } else {
                        file.path.clone()
                    };
                    file_rows = file_rows.child(
                        div()
                            .id(SharedString::from(format!("share-file-{file_index}")))
                            .rounded_lg()
                            .bg(rgb(PANEL))
                            .border_1()
                            .border_color(rgb(0x1c2d48))
                            .p_3()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .truncate()
                                            .text_sm()
                                            .text_color(rgb(TEXT))
                                            .child(file.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_xs()
                                            .text_color(rgb(MUTED))
                                            .child(format!(
                                                "{folder} · {} · 来自当前分享",
                                                file.size_text()
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("share-file-play-{file_index}")))
                                    .flex_none()
                                    .px_3()
                                    .py_1()
                                    .rounded_md()
                                    .bg(rgb(ACCENT_BG))
                                    .text_xs()
                                    .text_color(rgb(ACCENT))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(0x1c405a)))
                                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                        this.play_share_file(file_index, window, cx)
                                    }))
                                    .child("转存并播放"),
                            ),
                    );
                }
                if self.share_files.len() > 15 {
                    file_rows = file_rows.child(div().text_xs().text_color(rgb(FAINT)).child(format!(
                        "还有 {} 个文件（按大小排序只显示前 15 个）。",
                        self.share_files.len() - 15
                    )));
                }
                if !self.share_files.is_empty() {
                    files_panel = files_panel.child(file_rows);
                }
                card = card.child(files_panel);
            }
            share_rows = share_rows.child(card);
        }
        section.child(share_rows).into_any_element()
    }

    fn render_sources(&self, cx: &mut Context<Self>) -> AnyElement {
        let heading = if let Some(item) = &self.selected {
            if item.is_series() {
                format!("片源 · S{:02}E{:02}", self.detail_season, self.detail_episode)
            } else {
                "片源".to_string()
            }
        } else {
            "片源".to_string()
        };

        let mut column = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT)).child(heading))
            .child(div().text_xs().text_color(rgb(MUTED)).child("网盘 / 直链优先 · 磁力兜底（librqbit 后台下载，边等边播）"));

        if !self.sources_loading {
            column = column.child(
                div()
                    .id("sources-retry")
                    .text_xs()
                    .text_color(rgb(ACCENT))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.load_sources(cx)))
                    .child("重新查询片源"),
            );
        }

        if self.sources_loading {
            column = column.child(div().text_sm().text_color(rgb(MUTED)).child("正在查询 Torrentio 与 Knaben…"));
        }
        if let Some(error) = &self.sources_error {
            column = column.child(
                div()
                    .rounded_lg()
                    .bg(rgb(0x32141c))
                    .border_1()
                    .border_color(rgb(0x6b2d3e))
                    .p_3()
                    .text_sm()
                    .text_color(rgb(0xffc0cc))
                    .child(format!("片源搜索失败：{error}")),
            );
        }
        if !self.detail_loading
            && !self.sources_loading
            && self.sources_error.is_none()
            && self.sources.is_empty()
        {
            column = column.child(div().text_sm().text_color(rgb(MUTED)).child(
                "没有找到可用的磁力候选（可能尚未上映 / 暂无做种）；可以换一部已上映的影片，或试试云分享。",
            ));
        }

        let mut rows = div().flex().flex_col().gap_2();
        for (index, candidate) in self.sources.iter().enumerate() {
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("source-{index}")))
                    .rounded_lg()
                    .bg(rgb(PANEL))
                    .border_1()
                    .border_color(rgb(0x1c2d48))
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .text_sm()
                                    .text_color(rgb(TEXT))
                                    .child(candidate.file_name.clone()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(ACCENT))
                                            .child(format!("{} · {}", candidate.metric_text(), candidate.size_text)),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("source-play-{index}")))
                                            .px_3()
                                            .py_1()
                                            .rounded_md()
                                            .bg(rgb(ACCENT_BG))
                                            .text_xs()
                                            .text_color(rgb(ACCENT))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .cursor_pointer()
                                            .hover(|style| style.bg(rgb(0x1c405a)))
                                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                                this.start_magnet_playback(window, index, cx)
                                            }))
                                            .child("磁力播放"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .truncate()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(candidate.detail_line())
                            .child(format!("· {}", candidate.origin)),
                    ),
            );
        }
        column.child(rows).into_any_element()
    }

    fn render_cloud(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut column = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_3xl().font_weight(FontWeight::BOLD).text_color(rgb(TEXT)).child("网盘"))
            .child(div().text_sm().text_color(rgb(MUTED)).child(match self.cloud_provider {
                CloudProvider::Quark => {
                    "夸克网盘 · 读取本机 cloud-session.json 的 DPAPI 会话；临时播放地址 + Cookie/Referer 交给 mpv"
                }
                CloudProvider::Baidu => {
                    "百度网盘 · 读取本机 DPAPI 会话；列出网盘目录，API 解析 dlink 后经本地 Range 代理交给 mpv"
                }
            }));
        let mut tabs = div().flex().items_center().gap_2();
        for (candidate, label) in [
            (CloudProvider::Quark, "夸克网盘"),
            (CloudProvider::Baidu, "百度网盘"),
        ] {
            let active = self.cloud_provider == candidate;
            tabs = tabs.child(
                div()
                    .id(SharedString::from(format!("cloud-tab-{label}")))
                    .px_4()
                    .py_2()
                    .rounded_md()
                    .bg(if active { rgb(ACCENT_BG) } else { rgb(PANEL) })
                    .text_sm()
                    .text_color(if active { rgb(ACCENT) } else { rgb(MUTED) })
                    .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(PANEL_HOVER)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.switch_cloud_provider(candidate, cx)
                    }))
                    .child(label),
            );
        }
        tabs = tabs.child(
            div()
                .id("cloud-login")
                .px_4()
                .py_2()
                .rounded_md()
                .bg(rgb(PANEL_HOVER))
                .text_sm()
                .text_color(rgb(TEXT))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(0x1c405a)))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    let provider = this.cloud_provider;
                    this.open_cloud_login(provider, cx)
                }))
                .child(format!("登录{}", self.cloud_provider.label())),
        );
        tabs = tabs.child(
            div()
                .id("cloud-reload-session")
                .px_4()
                .py_2()
                .rounded_md()
                .bg(rgb(PANEL))
                .text_sm()
                .text_color(rgb(MUTED))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(PANEL_HOVER)))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.reload_cloud_sessions(cx)
                }))
                .child("刷新会话"),
        );
        column = column.child(tabs);

        if let Some(notice) = &self.notice {
            column = column.child(
                div()
                    .rounded_lg()
                    .bg(rgb(PANEL))
                    .p_3()
                    .text_sm()
                    .text_color(rgb(ACCENT))
                    .child(notice.clone()),
            );
        }

        if self.active_cloud_session().is_none() {
            let provider_for_login = self.cloud_provider;
            column = column.child(
                div()
                    .rounded_lg()
                    .bg(rgb(PANEL))
                    .border_1()
                    .border_color(rgb(0x1c2d48))
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_sm().text_color(rgb(TEXT)).child(format!("未检测到{}会话", self.cloud_provider.label())))
                    .child(div().text_sm().text_color(rgb(MUTED)).child(
                        "点下方按钮打开内置 WebView2 登录窗口；登录成功后会话会 DPAPI 加密保存到本机（也可沿用旧版已保存的会话）。",
                    ))
                    .child(
                        div()
                            .id("cloud-login-empty")
                            .px_4()
                            .py_2()
                            .rounded_md()
                            .bg(rgb(ACCENT))
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(0x06111e))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.open_cloud_login(provider_for_login, cx)
                            }))
                            .child(format!("打开{}登录窗口", provider_for_login.label())),
                    )
                    .child(div().text_xs().text_color(rgb(FAINT)).child(format!(
                        "会话文件位置：{}",
                        self.store.root.join("cloud-session.json").display()
                    ))),
            );
            return column.into_any_element();
        }

        let path = self
            .cloud_stack
            .iter()
            .map(|(_, name)| name.as_str())
            .collect::<Vec<_>>()
            .join(" / ");
        let mut toolbar = div()
            .flex()
            .items_center()
            .gap_3()
            .child(div().text_sm().text_color(rgb(TEXT)).child(path));
        if self.cloud_stack.len() > 1 {
            toolbar = toolbar.child(
                div()
                    .id("cloud-up")
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .bg(rgb(PANEL))
                    .text_xs()
                    .text_color(rgb(TEXT))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(PANEL_HOVER)))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cloud_go_up(cx)))
                    .child("返回上一级"),
            );
        }
        toolbar = toolbar.child(
            div()
                .id("cloud-refresh")
                .px_3()
                .py_1()
                .rounded_md()
                .bg(rgb(ACCENT_BG))
                .text_xs()
                .text_color(rgb(ACCENT))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(0x1c405a)))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.load_cloud_folder(cx)))
                .child("刷新"),
        );
        column = column.child(toolbar);

        if self.cloud_loading {
            column = column.child(
                div()
                    .text_sm()
                    .text_color(rgb(MUTED))
                    .child(format!("正在读取{}文件列表…", self.cloud_provider.label())),
            );
        }
        if let Some(error) = &self.cloud_error {
            column = column.child(
                div()
                    .rounded_lg()
                    .bg(rgb(0x32141c))
                    .border_1()
                    .border_color(rgb(0x6b2d3e))
                    .p_3()
                    .text_sm()
                    .text_color(rgb(0xffc0cc))
                    .child(format!("网盘操作失败：{error}")),
            );
        }
        if !self.cloud_loading && self.cloud_error.is_none() && self.cloud_files.is_empty() {
            column = column.child(div().text_sm().text_color(rgb(MUTED)).child("这个文件夹是空的。"));
        }

        let mut rows = div().flex().flex_col().gap_2();
        for (index, file) in self.cloud_files.iter().enumerate() {
            let mut row = div()
                .id(SharedString::from(format!("cloud-row-{index}")))
                .rounded_lg()
                .bg(rgb(PANEL))
                .border_1()
                .border_color(rgb(0x1c2d48))
                .p_3()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .text_xs()
                                .text_color(if file.is_folder { rgb(ACCENT) } else { rgb(MUTED) })
                                .child(if file.is_folder { "目录" } else { "文件" }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .truncate()
                                        .text_sm()
                                        .text_color(rgb(TEXT))
                                        .child(file.name.clone()),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .text_color(rgb(MUTED))
                                        .child(file.size_text()),
                                ),
                        ),
                );

            if file.is_folder {
                row = row.child(
                    div()
                        .id(SharedString::from(format!("cloud-open-{index}")))
                        .flex_none()
                        .px_3()
                        .py_1()
                        .rounded_md()
                        .bg(rgb(PANEL_HOVER))
                        .text_xs()
                        .text_color(rgb(TEXT))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.open_cloud_folder(index, cx)
                        }))
                        .child("打开"),
                );
            } else if file.is_video() {
                row = row.child(
                    div()
                        .id(SharedString::from(format!("cloud-play-{index}")))
                        .flex_none()
                        .px_3()
                        .py_1()
                        .rounded_md()
                        .bg(rgb(ACCENT))
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(0x06111e))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(0xa8deff)))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.play_cloud_file(index, window, cx)
                        }))
                        .child("播放"),
                );
            } else {
                row = row.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(rgb(FAINT))
                        .child("非视频文件"),
                );
            }
            rows = rows.child(row);
        }
        column = column.child(rows).child(
            div()
                .text_xs()
                .text_color(rgb(FAINT))
                .child(match self.cloud_provider {
                    CloudProvider::Quark => {
                        "夸克网盘：自有文件直链播放；云分享搜索/查看/转存并播放可在影片详情页使用。百度网盘请切换上方标签。"
                    }
                    CloudProvider::Baidu => {
                        "百度网盘：读取 DPAPI 会话，列出网盘自有文件；dlink 签名地址经本地 Range 代理播放。Rust 自带登录窗口仍待接入。"
                    }
                }),
        );
        column.into_any_element()
    }

    fn render_favorites(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = div().flex().flex_col().gap_2();
        if self.store.state.favorites.is_empty() {
            list = list.child(div().text_sm().text_color(rgb(MUTED)).child("还没有收藏。"));
        }
        for (index, id) in self.store.state.favorites.iter().enumerate() {
            let resolved_title = self
                .store
                .state
                .favorite_titles
                .get(id)
                .cloned()
                .filter(|title| !title.trim().is_empty())
                .or_else(|| self.loaded_item_title(id));
            let title = resolved_title
                .clone()
                .unwrap_or_else(|| self.saved_title_refreshing_placeholder());
            let click_id = id.clone();
            let click_hint = resolved_title;
            list = list.child(
                div()
                    .id(SharedString::from(format!("favorite-row-{index}")))
                    .rounded_md()
                    .bg(rgb(PANEL))
                    .px_4()
                    .py_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(PANEL_HOVER)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.open_saved_item(&click_id, click_hint.as_deref(), cx)
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .truncate()
                                    .text_sm()
                                    .text_color(rgb(TEXT))
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(MUTED))
                                    .child("收藏的影片 · 点击查看详情"),
                            ),
                    )
                    .child(div().flex_none().text_xs().text_color(rgb(ACCENT)).child("查看详情 ›")),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_3xl().font_weight(FontWeight::BOLD).text_color(rgb(TEXT)).child("收藏"))
            .child(if let Some(notice) = &self.notice {
                div()
                    .text_sm()
                    .text_color(rgb(ACCENT))
                    .child(notice.clone())
                    .into_any_element()
            } else {
                div().into_any_element()
            })
            .child(list)
    }

    fn render_history(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = div().flex().flex_col().gap_2();
        if self.store.state.history.is_empty() {
            list = list.child(div().text_sm().text_color(rgb(MUTED)).child("还没有播放记录。"));
        }
        for (index, record) in self.store.state.history.iter().enumerate() {
            let resolved_title = if !record.title.trim().is_empty() {
                Some(record.title.clone())
            } else {
                self.loaded_item_title(&record.media_id).or_else(|| {
                    self.store
                        .state
                        .favorite_titles
                        .get(&record.media_id)
                        .cloned()
                        .filter(|title| !title.trim().is_empty())
                })
            };
            let title = resolved_title
                .clone()
                .unwrap_or_else(|| self.saved_title_refreshing_placeholder());
            let episode = if record.season > 0 || record.episode > 0 {
                format!("  ·  S{:02}E{:02}", record.season, record.episode)
            } else {
                String::new()
            };
            let position = format!(
                "{} / {}",
                format_clock(record.position_seconds),
                format_clock(record.duration_seconds)
            );
            let provider = if record.provider_name.is_empty() {
                "播放记录"
            } else {
                record.provider_name.as_str()
            };
            let detail = format!("{position}  ·  {provider}  ·  {}", record.source_label);
            list = list.child(
                div()
                    .id(SharedString::from(format!("history-row-{index}")))
                    .rounded_md()
                    .bg(rgb(PANEL))
                    .px_4()
                    .py_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(PANEL_HOVER)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.resume_history(index, window, cx)
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .truncate()
                                    .text_sm()
                                    .text_color(rgb(TEXT))
                                    .child(format!("{title}{episode}")),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .text_color(rgb(MUTED))
                                    .child(detail),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(rgb(ACCENT))
                            .child("继续播放 ›"),
                    ),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_3xl().font_weight(FontWeight::BOLD).text_color(rgb(TEXT)).child("历史"))
            .child(if let Some(notice) = &self.notice {
                div()
                    .text_sm()
                    .text_color(rgb(ACCENT))
                    .child(notice.clone())
                    .into_any_element()
            } else {
                div().into_any_element()
            })
            .child(list)
    }

    fn render_settings(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let s = &self.store.state.settings;
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_3xl().font_weight(FontWeight::BOLD).text_color(rgb(TEXT)).child("设置"))
            .child(div().text_sm().text_color(rgb(MUTED)).child("NovaPlay for Windows · Rust + GPUI 重写"))
            .child(div().text_sm().text_color(rgb(MUTED)).child(format!("数据目录：{}", self.store.root.display())))
            .child(div().text_sm().text_color(rgb(ACCENT)).child(self.notice.clone().unwrap_or_default()))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(TEXT))
                    .child("片源与搜索来源（点击切换，立即保存）"),
            )
            .child(settings_toggle(
                cx,
                SettingToggle::Torrentio,
                "Torrentio 磁力来源",
                "免费磁力兜底候选来源之一",
                s.enable_torrentio,
            ))
            .child(settings_toggle(
                cx,
                SettingToggle::Knaben,
                "Knaben 磁力来源",
                "免费磁力兜底候选来源之一",
                s.enable_knaben,
            ))
            .child(settings_toggle(
                cx,
                SettingToggle::QuarkShares,
                "夸克云分享搜索",
                "影片详情页的「搜索夸克云分享」",
                s.search_quark_shares,
            ))
            .child(settings_toggle(
                cx,
                SettingToggle::AutoSubtitles,
                "自动匹配并加载字幕",
                "播放时按语言、分辨率、版本和资源名匹配度选择一条并在后台加载",
                s.auto_align_subtitles,
            ))
            .child(div().text_sm().text_color(rgb(TEXT)).child("缓存与空间"))
            .child(
                div()
                    .rounded_lg()
                    .bg(rgb(PANEL))
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(TEXT))
                            .child(format!(
                                "当前缓存合计：{}",
                                cache::format_bytes(self.cache_usage.total())
                            )),
                    )
                    .child(div().text_xs().text_color(rgb(MUTED)).child(format!(
                        "海报 {} · 字幕 {} · 登录页缓存 {} · 磁力播放缓存 {}",
                        cache::format_bytes(self.cache_usage.posters),
                        cache::format_bytes(self.cache_usage.subtitles),
                        cache::format_bytes(self.cache_usage.webview),
                        cache::format_bytes(self.cache_usage.torrent),
                    )))
                    .child(div().text_xs().text_color(rgb(FAINT)).child(
                        "退出播放/下次启动自动清磁力缓存；海报与字幕按上限自动保留最新；登录页只清临时 HTTP/GPU 缓存，不删登录 Cookie。设置、收藏、历史、网盘会话不会删除。",
                    ))
                    .child(
                        div()
                            .id("cache-clear")
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .bg(rgb(ACCENT_BG))
                            .text_xs()
                            .text_color(rgb(ACCENT))
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(0x1c405a)))
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.clear_cache(cx)
                            }))
                            .child("立即清理缓存"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(ACCENT))
                            .child(self.cache_status.clone().unwrap_or_default()),
                    ),
            )
            .child(
                div()
                    .rounded_lg()
                    .bg(rgb(PANEL))
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .text_sm()
                    .text_color(rgb(TEXT))
                    .child(format!("硬件解码：{}", if s.hardware_decoding { "开" } else { "关" }))
                    .child(format!("自动播放：{}", if s.auto_play { "开" } else { "关" }))
                    .child(format!("片源优先：{}", if s.prefer_cloud_sources { "网盘优先" } else { "磁力优先（旧的；新策略为网盘/直链优先）" }))
                    .child(format!("播放速度：{:.2}× · 音量：{:.0}%", s.playback_speed, s.playback_volume)),
            )
            .child(div().text_xs().text_color(rgb(FAINT)).child("来源开关会写入 state.json 并在下一次查询片源/云分享时生效；硬件解码、音量/速度与网盘登录窗口仍在后续接入。"))
    }
}

impl NovaPlay {
    fn render_player_controls(
        &self,
        status: &PlayerStatus,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let duration = status.duration.max(0.0);
        let progress = if duration > 0.0 {
            (status.position / duration).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let bounds_store = self.seek_bounds.clone();
        let progress_bar = div()
            .id("player-progress")
            .relative()
            .h(px(if compact { 16. } else { 18. }))
            .w_full()
            .rounded_md()
            .bg(rgb(PANEL))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    if let Some(bounds) = this.seek_bounds.get() {
                        if bounds.size.width.as_f32() > 0.0 {
                            let ratio = ((event.position.x - bounds.origin.x).as_f32()
                                / bounds.size.width.as_f32())
                                .clamp(0.0, 1.0);
                            if let Some(player) = &this.player {
                                let duration = player.status().duration;
                                if duration > 0.0 {
                                    player.seek_absolute(duration * ratio as f64);
                                }
                            }
                            cx.notify();
                        }
                    }
                }),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .h(px(6.))
                            .w(relative(progress))
                            .rounded_md()
                            .bg(rgb(ACCENT)),
                    ),
            )
            .child(
                canvas(
                    move |bounds, _, _| {
                        bounds_store.set(Some(bounds));
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
                .size_full(),
            );
        let pause_button = div()
            .id("player-pause")
            .px_3()
            .py_2()
            .rounded_md()
            .bg(rgb(ACCENT))
            .text_color(rgb(0x06111e))
            .font_weight(FontWeight::SEMIBOLD)
            .text_sm()
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                if let Some(player) = &this.player {
                    player.toggle_pause();
                }
                cx.notify();
            }))
            .child(if status.paused { "▶ 播放" } else { "⏸ 暂停" });
        let back_button = div()
            .id("player-back-10")
            .px_3()
            .py_2()
            .rounded_md()
            .bg(rgb(PANEL))
            .text_sm()
            .text_color(rgb(TEXT))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(PANEL_HOVER)))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                if let Some(player) = &this.player {
                    player.seek_relative(-10.0);
                }
                cx.notify();
            }))
            .child(if compact { "−10s" } else { "−10 秒" });
        let forward_button = div()
            .id("player-forward-10")
            .px_3()
            .py_2()
            .rounded_md()
            .bg(rgb(PANEL))
            .text_sm()
            .text_color(rgb(TEXT))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(PANEL_HOVER)))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                if let Some(player) = &this.player {
                    player.seek_relative(10.0);
                }
                cx.notify();
            }))
            .child(if compact { "+10s" } else { "+10 秒" });
        let pause_status = if status.ended {
            "播放结束".to_string()
        } else if status.paused {
            "已暂停".to_string()
        } else if status.duration <= 0.0 {
            "正在缓冲…".to_string()
        } else {
            "正在播放".to_string()
        };
        let time_status = div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().text_sm().text_color(rgb(TEXT)).child(format!(
                "{} / {}",
                format_clock(status.position),
                format_clock(status.duration)
            )))
            .child(div().text_xs().text_color(rgb(MUTED)).child(pause_status));
        let current_mode = self.current_player_mode();
        let mut mode_buttons = div().flex().items_center().gap_1().flex_wrap();
        for (mode, label, id) in [
            (PlayerMode::Default, "默认", "player-mode-default"),
            (PlayerMode::Wide, "宽屏", "player-mode-wide"),
            (PlayerMode::Fullscreen, "全屏", "player-mode-fullscreen"),
            (PlayerMode::Floating, "悬浮", "player-mode-floating"),
        ] {
            let active = current_mode == mode;
            mode_buttons = mode_buttons.child(
                div()
                    .id(id)
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(if active { rgb(ACCENT_BG) } else { rgb(PANEL) })
                    .text_xs()
                    .text_color(if active { rgb(ACCENT) } else { rgb(MUTED) })
                    .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(PANEL_HOVER)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.set_player_mode(mode, window, cx)
                    }))
                    .child(label),
            );
        }
        let exit_button = div()
            .id("player-controls-exit")
            .px_2()
            .py_1()
            .rounded_md()
            .bg(rgb(PANEL))
            .text_xs()
            .text_color(rgb(MUTED))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(PANEL_HOVER)))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                if this.current_player_mode() != PlayerMode::Default {
                    this.set_player_mode(PlayerMode::Default, window, cx);
                }
                this.stop_player(cx);
            }))
            .child("退出播放");
        let mut controls = div()
            .flex()
            .flex_col()
            .w_full()
            .gap_2()
            .child(progress_bar);
        if compact {
            controls = controls
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .flex_wrap()
                        .child(pause_button)
                        .child(back_button)
                        .child(forward_button)
                        .child(time_status),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .flex_wrap()
                        .child(mode_buttons)
                        .child(div().flex_1())
                        .child(exit_button),
                );
        } else {
            controls = controls.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(pause_button)
                    .child(back_button)
                    .child(forward_button)
                    .child(time_status)
                    .child(div().flex_1())
                    .child(mode_buttons)
                    .child(exit_button),
            );
        }
        controls.into_any_element()
    }

    fn render_player(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(player) = self.player.clone() else {
            let mut column = div()
                .flex()
                .flex_col()
                .gap_3()
                .child(div().text_3xl().font_weight(FontWeight::BOLD).text_color(rgb(TEXT)).child("播放"));
            if let Some(magnet) = &self.magnet {
                let torrent = magnet.status();
                column = column.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .rounded_lg()
                        .bg(rgb(PANEL))
                        .border_1()
                        .border_color(rgb(0x1c2d48))
                        .p_4()
                        .child(div().text_sm().text_color(rgb(TEXT)).child(torrent.stage.clone()))
                        .child(div().text_xs().text_color(rgb(ACCENT)).child(format!(
                            "后台下载 {:.1}% · {:.0} / {:.0} MB",
                            torrent.progress_percent(),
                            torrent.progress_bytes as f64 / 1_048_576.0,
                            torrent.total_bytes as f64 / 1_048_576.0
                        )))
                        .child(div().text_xs().text_color(rgb(MUTED)).child(
                            "磁力只是兜底：选中的文件会在后台下载，同时由本地 librqbit 媒体服务提供给 mpv；拿到元数据后会自动开始播放。",
                        )),
                );
            } else {
                column = column.child(
                    div()
                        .rounded_lg()
                        .bg(rgb(PANEL))
                        .p_4()
                        .text_sm()
                        .text_color(rgb(MUTED))
                        .child("当前没有可播放的媒体。"),
                );
            }
            if let Some(error) = &self.player_error {
                column = column.child(
                    div()
                        .rounded_lg()
                        .bg(rgb(0x32141c))
                        .border_1()
                        .border_color(rgb(0x6b2d3e))
                        .p_3()
                        .text_sm()
                        .text_color(rgb(0xffc0cc))
                        .child(format!("播放器没有启动：{error}")),
                );
            }
            column = column.child(
                div()
                    .id("player-back")
                    .text_sm()
                    .text_color(rgb(ACCENT))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.page = if this.selected.is_some() { Page::Detail } else { Page::Home };
                        cx.notify();
                    }))
                    .child("← 返回"),
            );
            return column.into_any_element();
        };

        let status = player.status();
        if self.current_player_mode() != PlayerMode::Default {
            let mode = self.current_player_mode();
            let cinema_video = player.clone();
            let mut cinema = div()
                .flex()
                .flex_col()
                .gap_2()
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .child(
                    div()
                        .flex_1()
                        .w_full()
                        .min_h(px(160.))
                        .rounded_md()
                        .overflow_hidden()
                        .bg(rgb(0x000000))
                        .child(
                            canvas(
                                move |bounds, window, _| {
                                    cinema_video.place(bounds, window);
                                },
                                |_, _, _, _| {},
                            )
                            .size_full(),
                        ),
                );
            if self.controls_visible {
                cinema = cinema.child(self.render_player_controls(
                    &status,
                    mode == PlayerMode::Floating,
                    cx,
                ));
            }
            if let Some(error) = &status.error {
                cinema = cinema.child(
                    div()
                        .text_xs()
                        .text_color(rgb(0xffc0cc))
                        .child(format!("播放出错：{error}")),
                );
            }
            return cinema.into_any_element();
        }
        let video = player.clone();

        let mut root = div()
            .flex()
            .flex_col()
            .gap_3()
            .flex_1()
            .min_h(px(0.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT))
                            .child(self.player_title.clone()),
                    )
                    .child(
                        div()
                            .id("player-exit")
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .bg(rgb(PANEL))
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(PANEL_HOVER)))
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                if this.is_fullscreen {
                                    window.toggle_fullscreen();
                                    this.is_fullscreen = false;
                                }
                                this.stop_player(cx);
                            }))
                            .child("退出播放"),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .min_h(px(190.))
                    .rounded_lg()
                    .overflow_hidden()
                    .bg(rgb(0x000000))
                    .child(
                        canvas(
                            move |bounds, window, _| {
                                video.place(bounds, window);
                            },
                            |_, _, _, _| {},
                        )
                        .size_full(),
                    ),
            )
            .child(self.render_player_controls(&status, false, cx));

        if let Some(error) = &status.error {
            root = root.child(
                div()
                    .rounded_lg()
                    .bg(rgb(0x32141c))
                    .border_1()
                    .border_color(rgb(0x6b2d3e))
                    .p_3()
                    .text_sm()
                    .text_color(rgb(0xffc0cc))
                    .child(format!("播放出错：{error}")),
            );
        }
        if let Some(magnet) = &self.magnet {
            let torrent = magnet.status();
            let torrent_line = if status.duration <= 0.0 && !status.ended {
                format!(
                    "磁力兜底 · 后台下载 {:.1}% · 正在等待播放器缓冲…",
                    torrent.progress_percent()
                )
            } else {
                torrent.stage
            };
            root = root
                .child(div().text_xs().text_color(rgb(MUTED)).child(torrent_line));
        }
        if let Some(position) = self.player_resumed_from {
            root = root.child(
                div()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(format!("已从 {} 继续播放", format_clock(position))),
            );
        }
        let mut subtitle_panel = div()
            .rounded_lg()
            .bg(rgb(PANEL))
            .p_3()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_xs().text_color(rgb(TEXT)).child("在线字幕 · OpenSubtitles"))
                    .child(
                        div()
                            .id("subtitle-search")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(rgb(ACCENT_BG))
                            .text_xs()
                            .text_color(rgb(ACCENT))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.load_subtitles(false, cx)
                            }))
                            .child("搜索字幕"),
                    )
                    .child(
                        div()
                            .id("subtitle-delay-minus")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(rgb(PANEL_HOVER))
                            .text_xs()
                            .text_color(rgb(TEXT))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.adjust_subtitle_delay(-0.2, cx)
                            }))
                            .child("字幕 −0.2s"),
                    )
                    .child(div().text_xs().text_color(rgb(MUTED)).child(format!(
                        "延迟 {:+.1}s",
                        self.subtitle_delay
                    )))
                    .child(
                        div()
                            .id("subtitle-delay-plus")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(rgb(PANEL_HOVER))
                            .text_xs()
                            .text_color(rgb(TEXT))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.adjust_subtitle_delay(0.2, cx)
                            }))
                            .child("字幕 +0.2s"),
                    ),
            );
        if self.subtitle_loading {
            subtitle_panel = subtitle_panel
                .child(div().text_xs().text_color(rgb(MUTED)).child("正在搜索在线字幕…"));
        }
        if let Some(error) = &self.subtitle_error {
            subtitle_panel = subtitle_panel
                .child(div().text_xs().text_color(rgb(0xffc0cc)).child(error.clone()));
        }
        if let Some(message) = &self.subtitle_message {
            subtitle_panel = subtitle_panel
                .child(div().text_xs().text_color(rgb(ACCENT)).child(message.clone()));
        }
        let mut subtitle_rows = div().flex().flex_col().gap_1();
        let page_size = 3usize;
        let total_subtitles = self.subtitle_results.len();
        let page_count = total_subtitles.div_ceil(page_size).max(1);
        let page = self.subtitle_page.min(page_count.saturating_sub(1));
        let page_start = page * page_size;
        let page_end = (page_start + page_size).min(total_subtitles);
        if total_subtitles > 0 {
            subtitle_rows = subtitle_rows.child(div().text_xs().text_color(rgb(FAINT)).child(
                format!(
                    "共 {} 条 · 按中文优先 · 分辨率/版本/资源名匹配度排序 · 每页 {} 条",
                    total_subtitles, page_size
                ),
            ));
        }
        let mut subtitle_list = div()
            .flex()
            .flex_col()
            .gap_1();
        for index in page_start..page_end {
            let subtitle = &self.subtitle_results[index];
            let mut label = subtitle.display_text();
            if index == 0 {
                label = format!("推荐 · {label}");
            }
            subtitle_list = subtitle_list.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(label),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("subtitle-apply-{index}")))
                            .flex_none()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(rgb(PANEL_HOVER))
                            .text_xs()
                            .text_color(rgb(TEXT))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.apply_subtitle(index, cx)
                            }))
                            .child("加载"),
                    ),
            );
        }
        subtitle_rows = subtitle_rows.child(subtitle_list);
        if page_count > 1 {
            subtitle_rows = subtitle_rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("subtitle-prev")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(if page > 0 { rgb(PANEL_HOVER) } else { rgb(PANEL) })
                            .text_xs()
                            .text_color(if page > 0 { rgb(TEXT) } else { rgb(FAINT) })
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.subtitle_page = this.subtitle_page.saturating_sub(1);
                                cx.notify();
                            }))
                            .child("‹ 上一页"),
                    )
                    .child(div().text_xs().text_color(rgb(MUTED)).child(format!(
                        "第 {}/{} 页 · 共 {} 条",
                        page + 1,
                        page_count,
                        total_subtitles
                    )))
                    .child(
                        div()
                            .id("subtitle-next")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(if page + 1 < page_count { rgb(PANEL_HOVER) } else { rgb(PANEL) })
                            .text_xs()
                            .text_color(if page + 1 < page_count { rgb(TEXT) } else { rgb(FAINT) })
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                let pages = this.subtitle_results.len().div_ceil(3).max(1);
                                if this.subtitle_page + 1 < pages {
                                    this.subtitle_page += 1;
                                }
                                cx.notify();
                            }))
                            .child("下一页 ›"),
                    ),
            );
        }
        root = root.child(subtitle_panel.child(subtitle_rows));
        root.into_any_element()
    }
}

fn poster_cache_file(root: &Path, url: &str) -> PathBuf {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in url.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let extension = if url.to_ascii_lowercase().contains(".png") {
        "png"
    } else {
        "jpg"
    };
    root.join("poster-cache")
        .join(format!("{hash:016x}.{extension}"))
}

fn fetch_and_cache_poster(root: &Path, url: &str) -> anyhow::Result<(String, PathBuf)> {
    let client = tmdb::http_client()?;
    let response = client.get(url).send()?.error_for_status()?;
    let bytes = response.bytes()?;
    if bytes.len() < 512 {
        return Err(anyhow::anyhow!("海报响应过小"));
    }
    let path = poster_cache_file(root, url);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension(format!("tmp-{}", std::process::id()));
    std::fs::write(&temp, &bytes)?;
    if let Err(error) = std::fs::rename(&temp, &path) {
        let _ = std::fs::remove_file(&temp);
        if !path.is_file() {
            return Err(error.into());
        }
    }
    Ok((url.to_string(), path))
}

fn history_source_json(value: serde_json::Value) -> String {
    format!("novaplay:{value}")
}

#[repr(C)]
#[derive(Default)]
struct WinRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
#[derive(Default)]
struct WinPoint {
    x: i32,
    y: i32,
}

const SW_RESTORE: i32 = 9;
const SWP_NOSIZE: u32 = 0x0001;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_SHOWWINDOW: u32 = 0x0040;
const HWND_TOPMOST: *mut std::ffi::c_void = -1isize as *mut std::ffi::c_void;
const HWND_NOTOPMOST: *mut std::ffi::c_void = -2isize as *mut std::ffi::c_void;

#[link(name = "user32")]
unsafe extern "system" {
    fn IsZoomed(hwnd: *mut std::ffi::c_void) -> i32;
    fn ShowWindow(hwnd: *mut std::ffi::c_void, command: i32) -> i32;
    fn SetWindowPos(
        hwnd: *mut std::ffi::c_void,
        insert_after: *mut std::ffi::c_void,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> i32;
    fn GetWindowRect(hwnd: *mut std::ffi::c_void, rect: *mut WinRect) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn GetCursorPos(point: *mut WinPoint) -> i32;
    fn LoadImageW(
        instance: *mut std::ffi::c_void,
        name: *const u16,
        image_type: u32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> *mut std::ffi::c_void;
    fn SendMessageW(
        hwnd: *mut std::ffi::c_void,
        message: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize;
}

fn window_hwnd(window: &Window) -> Option<*mut std::ffi::c_void> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Some(win32.hwnd.get() as *mut std::ffi::c_void),
        _ => None,
    }
}

fn set_window_icon(window: &mut Window) {
    let Some(hwnd) = window_hwnd(window) else {
        return;
    };
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("app.ico"));
            candidates.push(dir.join("installer").join("app.ico"));
        }
    }
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("installer").join("app.ico"));
    for path in candidates {
        if !path.is_file() {
            continue;
        }
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        unsafe {
            let small = LoadImageW(
                std::ptr::null_mut(),
                wide.as_ptr(),
                1,
                GetSystemMetrics(49),
                GetSystemMetrics(49),
                0x0010,
            );
            if !small.is_null() {
                SendMessageW(hwnd, 0x0080, 0, small as isize);
            }
            let large = LoadImageW(
                std::ptr::null_mut(),
                wide.as_ptr(),
                1,
                GetSystemMetrics(11),
                GetSystemMetrics(11),
                0x0010,
            );
            if !large.is_null() {
                SendMessageW(hwnd, 0x0080, 1, large as isize);
            }
        }
        break;
    }
}

fn format_clock(seconds: f64) -> String {
    if !seconds.is_finite() || seconds <= 0.0 {
        return "0:00".to_string();
    }
    let total = seconds as u64;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

fn settings_toggle(
    cx: &mut Context<NovaPlay>,
    key: SettingToggle,
    label: &'static str,
    detail: &'static str,
    enabled: bool,
) -> impl IntoElement {
    div()
        .id(SharedString::from(format!("setting-{label}")))
        .rounded_lg()
        .bg(rgb(PANEL))
        .border_1()
        .border_color(if enabled { rgb(0x1c5d85) } else { rgb(0x1c2d48) })
        .px_4()
        .py_3()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .cursor_pointer()
        .hover(|style| style.bg(rgb(PANEL_HOVER)))
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_setting(key, cx)))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_sm().text_color(rgb(TEXT)).child(label))
                .child(div().text_xs().text_color(rgb(MUTED)).child(detail)),
        )
        .child(
            div()
                .px_3()
                .py_1()
                .rounded_md()
                .bg(if enabled { rgb(ACCENT_BG) } else { rgb(PANEL_HOVER) })
                .text_xs()
                .text_color(if enabled { rgb(ACCENT) } else { rgb(MUTED) })
                .child(if enabled { "已开启" } else { "已关闭" }),
        )
}

impl Render for NovaPlay {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.page {
            Page::Home => self.render_home(cx).into_any_element(),
            Page::Search => self.render_search(cx),
            Page::Cloud => self.render_cloud(cx),
            Page::Favorites => self.render_favorites(cx).into_any_element(),
            Page::History => self.render_history(cx).into_any_element(),
            Page::Settings => self.render_settings(cx).into_any_element(),
            Page::Detail => self.render_detail(cx),
            Page::Player => self.render_player(cx),
        };

        let cinematic = self.page == Page::Player
            && (self.is_fullscreen || self.theater_mode || self.floating_mode);
        let mut root = div().flex().size_full().bg(rgb(BG)).text_color(rgb(TEXT));
        if !cinematic {
            root = root.child(self.render_sidebar(cx));
        }
        let mut main = div().flex_1().h_full().min_w(px(0.)).flex().flex_col();
        if !cinematic {
            main = main.child(
                div()
                    .h(px(38.))
                    .flex()
                    .items_center()
                    .px_6()
                    .text_xs()
                    .text_color(rgb(FAINT))
                    .child("NOVAPLAY  /  WINDOWS  /  GPUI"),
            );
        }
        let area: AnyElement = if cinematic && self.is_fullscreen {
            div()
                .flex_1()
                .min_w(px(0.))
                .min_h(px(0.))
                .flex()
                .flex_col()
                .child(content)
                .into_any_element()
        } else if cinematic {
            div()
                .flex_1()
                .min_w(px(0.))
                .min_h(px(0.))
                .px_3()
                .py_3()
                .flex()
                .flex_col()
                .child(content)
                .into_any_element()
        } else if self.page == Page::Player {
            div()
                .flex_1()
                .min_w(px(0.))
                .min_h(px(0.))
                .px_8()
                .pb_8()
                .flex()
                .flex_col()
                .child(content)
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_w(px(0.))
                .min_h(px(0.))
                .px_8()
                .pb_8()
                .id("content-scroll")
                .overflow_y_scroll()
                .child(content)
                .into_any_element()
        };
        root.track_focus(&self.focus_handle)
            .key_context(if self.page == Page::Player {
                "Player"
            } else {
                "NovaPlay"
            })
            .on_action(cx.listener(Self::on_toggle_fullscreen))
            .on_action(cx.listener(Self::on_escape_player))
            .on_action(cx.listener(Self::on_toggle_play))
            .on_action(cx.listener(Self::on_seek_back))
            .on_action(cx.listener(Self::on_seek_forward))
            .child(main.child(area))
    }
}

fn main() {
    let play_arg = {
        let args: Vec<String> = std::env::args().collect();
        args.windows(2)
            .find(|pair| pair[0] == "--play")
            .map(|pair| pair[1].clone())
    };
    application().run(move |cx: &mut App| {
        text_input::bind_keys(cx);
        cx.bind_keys([
            KeyBinding::new("f11", ToggleFullscreen, None),
            KeyBinding::new("escape", EscapePlayer, Some("Player")),
            KeyBinding::new("space", TogglePlay, Some("Player")),
            KeyBinding::new("left", SeekBack, Some("Player")),
            KeyBinding::new("right", SeekForward, Some("Player")),
        ]);
        let bounds = Bounds::centered(None, size(px(1080.0), px(700.0)), cx);
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("NovaPlay".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            |window, cx| {
                let view = cx.new(NovaPlay::new);
                set_window_icon(window);
                view
            },
        );
        if let Some(media) = play_arg {
            cx.spawn(async move |cx| {
                let window = opened.await?;
                window.update(cx, |view, window, cx| {
                    let title = std::path::Path::new(&media)
                        .file_name()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_else(|| "本地视频".to_string());
                    view.start_player(window, &media, &title, cx);
                })?;
                anyhow::Ok(())
            })
            .detach_and_log_err(cx);
        } else {
            opened.detach_and_log_err(cx);
        }
        cx.activate(true);
    });
}
