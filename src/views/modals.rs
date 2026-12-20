//! Animated frosted-backdrop modals: Command Palette, Settings, Sign-in/Cookie, Note Editor, Lightbox, and Help.
use crate::{
    NoteEditor, PaletteAction, PaletteItem, PaletteScope, RustZone, View, cache, motion, platform,
    theme::{self, palette},
    ui::{
        button, button_accent, button_icon, caption, contrast_text, divider_color, divider_subtle,
        font_mono, font_ui, h_divider, icon, icon_button, kbd, modal_shadow, pill, r_lg, r_md,
        r_pill, r_sm, rgb, scroll_spec, tint,
    },
};
use rune::{Color, Cursor, El, Span, SurfaceFit, col, el, row, text, text_input};

pub(super) fn modal_backdrop(key: &str, dismiss: impl Fn(&mut RustZone) + 'static, card: El) -> El {
    let dimmer = if cfg!(target_os = "android") {
        Color::BLACK.alpha(0.66)
    } else {
        Color::BLACK.alpha(0.58)
    };
    RustZone::with_ui_zoom(
        el().key(key)
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .px(16.0)
            .py(16.0)
            .center()
            .fill(dimmer)
            .transition(motion::backdrop_transition())
            .transition_motion(motion::snappy(), motion::snappy())
            .modal(true, dismiss)
            .child(card),
    )
}

const BUILTIN_FONTS: [Option<&str>; 3] = [None, Some("sans-serif"), Some("monospace")];

fn font_label(family: Option<&str>) -> &str {
    match family {
        None => "System (Default)",
        Some("sans-serif") => "System Sans",
        Some("monospace") => "System Mono",
        Some(name) => name,
    }
}

#[derive(Clone, Copy)]
enum FontChoice {
    Builtin(usize),
    Installed(usize),
}

impl FontChoice {
    fn family(self, s: &RustZone) -> Option<&str> {
        match self {
            Self::Builtin(i) => BUILTIN_FONTS[i],
            Self::Installed(i) => Some(&s.available_fonts[i]),
        }
    }

    fn key(self) -> String {
        match self {
            Self::Builtin(i) => format!("font-opt/builtin/{i}"),
            Self::Installed(i) => format!("font-opt/sys/{i}"),
        }
    }
}

/// Fast fuzzy matcher supporting multi-word queries and returning
/// `(score, merged_byte_ranges)` for inline accent highlighting.
pub(crate) fn fuzzy_match(haystack: &str, query: &str) -> Option<(i32, Vec<(usize, usize)>)> {
    let tokens: Vec<&str> = query.split_whitespace().collect();
    if tokens.is_empty() {
        return Some((0, Vec::new()));
    }
    let hay_chars: Vec<(usize, usize, char)> = haystack
        .char_indices()
        .map(|(i, c)| (i, i + c.len_utf8(), c))
        .collect();
    let hay_lower: Vec<char> = hay_chars
        .iter()
        .map(|(_, _, c)| c.to_ascii_lowercase())
        .collect();

    let mut total_score: i32 = 0;
    let mut ranges: Vec<(usize, usize)> = Vec::new();

    for token in tokens {
        let needle: Vec<char> = token.chars().map(|c| c.to_ascii_lowercase()).collect();
        if needle.is_empty() {
            continue;
        }
        // Prefer contiguous substring match if present (highest precision & cleanest highlight).
        let mut best_sub: Option<(usize, i32)> = None;
        if needle.len() <= hay_lower.len() {
            for start in 0..=hay_lower.len() - needle.len() {
                if hay_lower[start..start + needle.len()] == needle[..] {
                    let mut sc = 50 + (needle.len() as i32) * 14;
                    if start == 0 {
                        sc += 45;
                    } else if is_word_boundary(&hay_chars, start) {
                        sc += 25;
                    }
                    sc -= (start as i32).min(40);
                    if best_sub.is_none_or(|(_, best)| sc > best) {
                        best_sub = Some((start, sc));
                    }
                }
            }
        }
        if let Some((start, sc)) = best_sub {
            total_score += sc;
            let byte_start = hay_chars[start].0;
            let byte_end = hay_chars[start + needle.len() - 1].1;
            ranges.push((byte_start, byte_end));
            continue;
        }

        // Fall back to ordered subsequence match with boundary & adjacency bonuses.
        let mut ni = 0usize;
        let mut prev_hi: Option<usize> = None;
        let mut token_score: i32 = 0;
        let mut token_ranges: Vec<(usize, usize)> = Vec::with_capacity(needle.len());
        for (hi, &hc) in hay_lower.iter().enumerate() {
            if hc == needle[ni] {
                token_score += 10;
                if hi == 0 {
                    token_score += 24;
                } else if is_word_boundary(&hay_chars, hi) {
                    token_score += 18;
                }
                if let Some(prev) = prev_hi {
                    if hi == prev + 1 {
                        token_score += 14;
                    } else {
                        token_score -= ((hi - prev - 1) as i32).min(8);
                    }
                }
                token_ranges.push((hay_chars[hi].0, hay_chars[hi].1));
                prev_hi = Some(hi);
                ni += 1;
                if ni == needle.len() {
                    break;
                }
            }
        }
        if ni < needle.len() {
            return None;
        }
        total_score += token_score;
        ranges.extend(token_ranges);
    }

    // Prefer shorter, tighter titles on ties.
    total_score -= (hay_chars.len() as i32) / 8;

    // Sort & merge contiguous or overlapping byte ranges.
    ranges.sort_unstable_by_key(|&(s, _)| s);
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (s, e) in ranges {
        if let Some(last) = merged.last_mut()
            && s <= last.1
        {
            last.1 = last.1.max(e);
        } else {
            merged.push((s, e));
        }
    }
    Some((total_score, merged))
}

fn is_word_boundary(chars: &[(usize, usize, char)], idx: usize) -> bool {
    if idx == 0 {
        return true;
    }
    let prev = chars[idx - 1].2;
    let cur = chars[idx].2;
    matches!(prev, ' ' | '/' | '-' | '_' | '.' | ':' | '(' | '[')
        || (prev.is_lowercase() && cur.is_uppercase())
}

fn collect_palette_topics(
    cid: u64,
    cname: &str,
    modules: &[crate::api::Module],
    q: &str,
    out: &mut Vec<(i32, u8, PaletteItem)>,
) {
    for m in modules {
        for t in &m.topics {
            let subtitle = format!("{cname} / {}", m.title);
            let matched = if q.is_empty() {
                Some((0, Vec::new()))
            } else {
                fuzzy_match(&t.title, q).or_else(|| {
                    let combined = format!("{} {subtitle}", t.title);
                    fuzzy_match(&combined, q).map(|(sc, _)| (sc - 18, Vec::new()))
                })
            };
            if let Some((score, title_matches)) = matched {
                out.push((
                    score,
                    3,
                    PaletteItem {
                        title: t.title.clone(),
                        subtitle,
                        badge: t.kind(),
                        action: PaletteAction::Topic(cid, t.topic_id),
                        title_matches,
                        shortcut: None,
                    },
                ));
            }
        }
        collect_palette_topics(cid, cname, &m.modules, q, out);
    }
}

/// RAD-inspired duplicate-title disambiguation: when two items in the visible
/// result list share the same title (e.g. "Lecture Slides.pdf" across modules
/// or courses), append the distinguishing parent context directly into the
/// subtitle/title so they are immediately scannable.
pub(crate) fn disambiguate_palette_items(items: &mut [PaletteItem]) {
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for item in items.iter() {
        *counts.entry(item.title.to_lowercase()).or_insert(0) += 1;
    }
    for item in items.iter_mut() {
        if counts
            .get(&item.title.to_lowercase())
            .is_some_and(|&c| c > 1)
        {
            if let Some((_, tail)) = item.subtitle.rsplit_once(" / ") {
                if !tail.is_empty() && !item.title.contains(tail) {
                    item.title = format!("{} ({})", item.title, tail);
                }
            } else if !item.subtitle.is_empty() && !item.title.contains(&item.subtitle) {
                item.title = format!("{} ({})", item.title, item.subtitle);
            }
        }
    }
}

impl RustZone {
    pub fn palette_results(&self) -> std::sync::Arc<Vec<PaletteItem>> {
        let mut cache = self.palette_cache.borrow_mut();
        if cache.0 != self.palette_rev
            || cache.1 != self.palette_query()
            || cache.2 != self.palette_stack
        {
            *cache = (
                self.palette_rev,
                self.palette_query().to_owned(),
                self.palette_stack.clone(),
                std::sync::Arc::new(self.build_palette_results()),
            );
        }
        cache.3.clone()
    }

    pub fn close_palette(&mut self, tx: Option<&mut rune::Tx>) {
        self.restore_palette_theme_preview();
        self.palette_open = false;
        self.palette_edit.clear();
        self.palette_selected = 0;
        self.palette_stack.clear();
        if let Some(tx) = tx {
            tx.blur();
        }
    }

    pub fn push_palette_scope(&mut self, scope: PaletteScope) {
        if matches!(scope, PaletteScope::Themes) && self.palette_theme_restore.is_none() {
            self.palette_theme_restore = Some((*palette()).clone());
        }
        self.palette_stack.push(scope);
        self.palette_edit.clear();
        self.palette_selected = 0;
        self.sync_palette_theme_preview();
    }

    pub fn pop_palette_scope(&mut self) -> bool {
        if let Some(popped) = self.palette_stack.pop() {
            if matches!(popped, PaletteScope::Themes) {
                self.restore_palette_theme_preview();
            }
            self.palette_edit.clear();
            self.palette_selected = 0;
            true
        } else {
            false
        }
    }

    pub fn restore_palette_theme_preview(&mut self) {
        if let Some(orig) = self.palette_theme_restore.take() {
            theme::apply_animated(orig);
        }
    }

    pub fn sync_palette_theme_preview(&mut self) {
        let results = self.palette_results();
        let ix = self.palette_selected.min(results.len().saturating_sub(1));
        if let Some(item) = results.get(ix)
            && let PaletteAction::ApplyTheme(target) = &item.action
        {
            if self.palette_theme_restore.is_none() {
                self.palette_theme_restore = Some((*palette()).clone());
            }
            if let Some(mut preview) = theme::preview_theme(target.as_deref()) {
                if let Some(font) = &self.state.ui_font_override {
                    preview.font = font.clone();
                }
                if let Some(size) = self.state.ui_font_size {
                    preview.font_size = size;
                }
                theme::apply_animated(preview);
            }
        } else if !matches!(self.palette_stack.last(), Some(PaletteScope::Themes))
            && !self.palette_query().trim_start().starts_with(':')
        {
            self.restore_palette_theme_preview();
        }
    }

    fn build_theme_palette_items(&self, q: &str) -> Vec<PaletteItem> {
        let entries = if self.available_themes.is_empty() {
            theme::builtin_theme_entries()
        } else {
            self.available_themes.clone()
        };
        let mut scored: Vec<(i32, usize, PaletteItem)> = Vec::new();
        let active_name = self.state.theme_override.as_deref();
        let push_entry = |idx: usize,
                          title: String,
                          subtitle: String,
                          is_active: bool,
                          action: PaletteAction,
                          out: &mut Vec<(i32, usize, PaletteItem)>| {
            let badge = if is_active { "Active" } else { "Theme" };
            if q.is_empty() {
                out.push((
                    if is_active { 10 } else { 0 },
                    idx,
                    PaletteItem {
                        title,
                        subtitle,
                        badge: badge.into(),
                        action,
                        title_matches: Vec::new(),
                        shortcut: None,
                    },
                ));
            } else if let Some((sc, title_matches)) = fuzzy_match(&title, q) {
                out.push((
                    sc + if is_active { 4 } else { 0 },
                    idx,
                    PaletteItem {
                        title,
                        subtitle,
                        badge: badge.into(),
                        action,
                        title_matches,
                        shortcut: None,
                    },
                ));
            }
        };
        push_entry(
            0,
            "System / Default".into(),
            "Follow OS or Omarchy theme automatically".into(),
            active_name.is_none(),
            PaletteAction::ApplyTheme(None),
            &mut scored,
        );
        for (i, entry) in entries.iter().enumerate() {
            let is_active = active_name == Some(entry.name.as_str());
            push_entry(
                i + 1,
                entry.name.clone(),
                if entry.builtin {
                    "Built-in theme".into()
                } else {
                    "Custom theme".into()
                },
                is_active,
                PaletteAction::ApplyTheme(Some(entry.name.clone())),
                &mut scored,
            );
        }
        if !q.is_empty() {
            scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        }
        scored.into_iter().map(|(_, _, item)| item).collect()
    }

    fn index_hits(&self, q: &str, limit: usize) -> Vec<crate::full_text::FullTextHit> {
        if self.full_text.is_empty() || q.len() < 2 {
            return Vec::new();
        }
        let mut cached = self.index_query.borrow_mut();
        if cached.text == q && cached.limit == limit && cached.revision == self.index_revision {
            return cached.hits.clone();
        }
        let revision = self.index_revision;
        let query = q.to_owned();
        let marker = std::sync::Arc::new(());
        let weak = std::sync::Arc::downgrade(&marker);
        *cached = crate::IndexQuery {
            text: query.clone(),
            limit,
            revision,
            marker,
            hits: Vec::new(),
        };
        let index = self.full_text.clone();
        self.spawn_bg(move |tx, wake| {
            if weak.strong_count() == 0 {
                return;
            }
            let hits = index.search(&query, None, limit);
            let _ = tx.send_blocking(crate::AppMsg::Ui(Box::new(move |s| {
                let cached = s.index_query.get_mut();
                if weak.ptr_eq(&std::sync::Arc::downgrade(&cached.marker))
                    && revision == s.index_revision
                {
                    cached.hits = hits;
                    s.palette_cache.get_mut().0 = s.palette_rev.wrapping_sub(1);
                }
            })));
            if let Some(w) = wake {
                w();
            }
        });
        Vec::new()
    }

    fn build_palette_results(&self) -> Vec<PaletteItem> {
        let raw_q = self.palette_query().trim();

        // Scoped sub-lister (RAD query stack)
        if let Some(scope) = self.palette_stack.last() {
            match scope {
                PaletteScope::Themes => return self.build_theme_palette_items(raw_q),
                PaletteScope::Course {
                    id: cid,
                    title: cname,
                } => {
                    let mut scored: Vec<(i32, u8, PaletteItem)> = Vec::new();
                    if let Some(toc) = self.content_cache.get(cid) {
                        collect_palette_topics(*cid, cname, &toc.modules, raw_q, &mut scored);
                    }
                    if let Some(dls) = self.deadlines_cache.get(cid) {
                        for d in dls {
                            let (action, badge) = match d.kind {
                                crate::api::DeadlineKind::Assignment => {
                                    (PaletteAction::Assignment(*cid, d.id), "Assignment")
                                }
                                crate::api::DeadlineKind::Quiz => {
                                    (PaletteAction::Quiz(*cid, d.id), "Quiz")
                                }
                                crate::api::DeadlineKind::Event => continue,
                            };
                            let due = d
                                .due_date
                                .as_deref()
                                .map(crate::api::format_iso_short)
                                .unwrap_or_default();
                            let subtitle = if due.is_empty() {
                                cname.clone()
                            } else {
                                format!("{cname}   Due {due}")
                            };
                            let matched = if raw_q.is_empty() {
                                Some((4, Vec::new()))
                            } else {
                                fuzzy_match(&d.title, raw_q)
                            };
                            if let Some((sc, title_matches)) = matched {
                                scored.push((
                                    sc + 4,
                                    1,
                                    PaletteItem {
                                        title: d.title.clone(),
                                        subtitle,
                                        badge: badge.into(),
                                        action,
                                        title_matches,
                                        shortcut: None,
                                    },
                                ));
                            }
                        }
                    }
                    scored.sort_by(|a, b| {
                        b.0.cmp(&a.0)
                            .then_with(|| a.1.cmp(&b.1))
                            .then_with(|| a.2.title.len().cmp(&b.2.title.len()))
                            .then_with(|| a.2.title.cmp(&b.2.title))
                    });
                    scored.truncate(50);
                    let mut out: Vec<PaletteItem> = scored.into_iter().map(|(_, _, i)| i).collect();
                    disambiguate_palette_items(&mut out);
                    return out;
                }
            }
        }

        let (mode, q) = if let Some(rest) = raw_q.strip_prefix('>') {
            ('>', rest.trim())
        } else if let Some(rest) = raw_q.strip_prefix('@') {
            ('@', rest.trim())
        } else if let Some(rest) = raw_q.strip_prefix('#') {
            ('#', rest.trim())
        } else if let Some(rest) = raw_q.strip_prefix('?') {
            ('?', rest.trim())
        } else if let Some(rest) = raw_q.strip_prefix('!') {
            ('!', rest.trim())
        } else if let Some(rest) = raw_q.strip_prefix(':') {
            (':', rest.trim())
        } else {
            ('\0', raw_q)
        };
        if mode == ':' {
            return self.build_theme_palette_items(q);
        }
        let mut scored: Vec<(i32, u8, PaletteItem)> = Vec::new();

        // When opened empty, surface Recently Opened Topics first for instant 1-tap return.
        if mode == '\0' && q.is_empty() {
            for r in self.state.recent_topics.iter().take(5) {
                scored.push((
                    0,
                    0,
                    PaletteItem {
                        title: r.title.clone(),
                        subtitle: r.course_title.clone(),
                        badge: "Recent".into(),
                        action: PaletteAction::Topic(r.course_id, r.topic_id),
                        title_matches: Vec::new(),
                        shortcut: None,
                    },
                ));
            }
        }

        if mode == '\0' || mode == '>' {
            let builtins: &[(&str, &str, &str, Option<&'static str>, PaletteAction)] = &[
                (
                    "Courses",
                    "View all enrolled modules",
                    "View",
                    None,
                    PaletteAction::View(View::Courses),
                ),
                (
                    "Deadlines",
                    "Upcoming assignments & quizzes",
                    "View",
                    None,
                    PaletteAction::View(View::Deadlines),
                ),
                (
                    "Announcements",
                    "Course news feed",
                    "View",
                    None,
                    PaletteAction::View(View::Announcements),
                ),
                (
                    "Grades",
                    "All grades overview",
                    "View",
                    None,
                    PaletteAction::View(View::Grades),
                ),
                (
                    "Switch Theme…",
                    "Live-preview and apply a built-in or custom theme",
                    "Theme",
                    Some(":"),
                    PaletteAction::PushScope(PaletteScope::Themes),
                ),
                (
                    "Refresh data",
                    "Sync courses & content now",
                    "Action",
                    Some(if cfg!(target_os = "macos") {
                        "⌘R"
                    } else {
                        "Ctrl+R"
                    }),
                    PaletteAction::Refresh,
                ),
                (
                    "Toggle Module Sidebar",
                    "Collapse or expand the course modules sidebar",
                    "Action",
                    Some(if cfg!(target_os = "macos") {
                        "⌘\\"
                    } else {
                        "Ctrl+\\"
                    }),
                    PaletteAction::ToggleSidebar,
                ),
                (
                    "Reset Pane Layouts",
                    "Restore all resizable pane sizes and positions to default",
                    "Action",
                    None,
                    PaletteAction::ResetLayouts,
                ),
                (
                    "Toggle Instant Transitions",
                    "Switch between crisp and zero-latency instant UI motion",
                    "Action",
                    None,
                    PaletteAction::ToggleReducedMotion,
                ),
                (
                    "Sign in with Browser",
                    "Open DMU SSO sign-in popup",
                    "Auth",
                    None,
                    PaletteAction::BrowserLogin,
                ),
                (
                    "Paste Session Cookie",
                    "Manually update session cookie",
                    "Auth",
                    None,
                    PaletteAction::CookieModal,
                ),
                (
                    "Settings",
                    "Themes, font, keyring, cache",
                    "App",
                    Some(if cfg!(target_os = "macos") {
                        "⌘,"
                    } else {
                        "Ctrl+,"
                    }),
                    PaletteAction::Settings,
                ),
                (
                    "Setup & Onboarding",
                    "Guided DMU sign-in, keyring & theme setup",
                    "App",
                    None,
                    PaletteAction::Onboarding,
                ),
                (
                    "Index Cached Files for Full-Text Search",
                    "Scan synced PDFs, slides, DOCX, HTML, and notes locally",
                    "Search",
                    None,
                    PaletteAction::RebuildFullTextIndex,
                ),
                (
                    "Export Course Revision Sheet",
                    "Compile bookmarks, highlights, and notes into Markdown",
                    "Study",
                    None,
                    PaletteAction::ExportRevisionSheet,
                ),
                (
                    "Drill Flashcards from Course Notes",
                    "Practice Q:/A: and heading cards from this course's notes",
                    "Study",
                    None,
                    PaletteAction::StartNoteFlashcards,
                ),
            ];
            for (title, sub, badge, shortcut, action) in builtins {
                if q.is_empty() {
                    scored.push((
                        0,
                        1,
                        PaletteItem {
                            title: (*title).into(),
                            subtitle: (*sub).into(),
                            badge: (*badge).into(),
                            action: action.clone(),
                            title_matches: Vec::new(),
                            shortcut: *shortcut,
                        },
                    ));
                } else if let Some((sc, title_matches)) = fuzzy_match(title, q)
                    .or_else(|| fuzzy_match(sub, q).map(|(s, _)| (s - 15, Vec::new())))
                {
                    scored.push((
                        sc + 8,
                        1,
                        PaletteItem {
                            title: (*title).into(),
                            subtitle: (*sub).into(),
                            badge: (*badge).into(),
                            action: action.clone(),
                            title_matches,
                            shortcut: *shortcut,
                        },
                    ));
                }
            }
        }

        if mode == '\0' || mode == '@' {
            for c in &self.courses {
                let title = c.title();
                let label = c.label();
                let pinned_bonus = if self.state.is_course_pinned(c.id) {
                    6
                } else {
                    0
                };
                if q.is_empty() {
                    scored.push((
                        pinned_bonus,
                        2,
                        PaletteItem {
                            title: title.to_owned(),
                            subtitle: label.to_owned(),
                            badge: if pinned_bonus > 0 {
                                "Pinned".into()
                            } else {
                                "Course".into()
                            },
                            action: PaletteAction::Course(c.id),
                            title_matches: Vec::new(),
                            shortcut: Some("Tab ▸"),
                        },
                    ));
                } else if let Some((sc, title_matches)) = fuzzy_match(title, q)
                    .or_else(|| fuzzy_match(label, q).map(|(s, _)| (s - 10, Vec::new())))
                {
                    scored.push((
                        sc + 4 + pinned_bonus,
                        2,
                        PaletteItem {
                            title: title.to_owned(),
                            subtitle: label.to_owned(),
                            badge: "Course".into(),
                            action: PaletteAction::Course(c.id),
                            title_matches,
                            shortcut: Some("Tab ▸"),
                        },
                    ));
                }
            }
        }

        if mode == '!' || (mode == '\0' && !q.is_empty()) {
            for (cid, dls) in &self.deadlines_cache {
                let cname = self
                    .courses
                    .iter()
                    .find(|c| c.id == *cid)
                    .map(|c| c.title().to_owned())
                    .unwrap_or_default();
                for d in dls {
                    let action = match d.kind {
                        crate::api::DeadlineKind::Assignment => {
                            PaletteAction::Assignment(*cid, d.id)
                        }
                        crate::api::DeadlineKind::Quiz => PaletteAction::Quiz(*cid, d.id),
                        crate::api::DeadlineKind::Event => continue,
                    };
                    let badge = match d.kind {
                        crate::api::DeadlineKind::Assignment => "Assignment",
                        crate::api::DeadlineKind::Quiz => "Quiz",
                        crate::api::DeadlineKind::Event => continue,
                    };
                    let due = d
                        .due_date
                        .as_deref()
                        .map(crate::api::format_iso_short)
                        .unwrap_or_default();
                    let subtitle = if due.is_empty() {
                        cname.clone()
                    } else {
                        format!("{cname}   Due {due}")
                    };
                    if q.is_empty() {
                        scored.push((
                            0,
                            3,
                            PaletteItem {
                                title: d.title.clone(),
                                subtitle,
                                badge: badge.into(),
                                action,
                                title_matches: Vec::new(),
                                shortcut: None,
                            },
                        ));
                    } else if let Some((sc, title_matches)) =
                        fuzzy_match(&d.title, q).or_else(|| {
                            let combined = format!("{} {cname}", d.title);
                            fuzzy_match(&combined, q).map(|(s, _)| (s - 14, Vec::new()))
                        })
                    {
                        scored.push((
                            sc + 2,
                            3,
                            PaletteItem {
                                title: d.title.clone(),
                                subtitle,
                                badge: badge.into(),
                                action,
                                title_matches,
                                shortcut: None,
                            },
                        ));
                    }
                }
            }
        }

        if mode == '#' || (mode == '\0' && !q.is_empty()) {
            for (cid, toc) in &self.content_cache {
                let cname = self
                    .courses
                    .iter()
                    .find(|c| c.id == *cid)
                    .map(|c| c.title().to_owned())
                    .unwrap_or_default();
                collect_palette_topics(*cid, &cname, &toc.modules, q, &mut scored);
            }
        }

        if mode == '?' || (mode == '\0' && q.len() >= 3) {
            let limit = if mode == '?' { 24 } else { 8 };
            for hit in self.index_hits(q, limit) {
                let cname = self
                    .courses
                    .iter()
                    .find(|c| c.id == hit.course_id)
                    .map(|c| c.title().to_owned())
                    .unwrap_or_default();
                let loc = if hit.is_note {
                    "Note".to_owned()
                } else if hit.total_pages > 1 {
                    let unit = if hit.kind.eq_ignore_ascii_case("PPTX") {
                        "Slide"
                    } else {
                        "Page"
                    };
                    format!("{unit} {}", hit.page_ix + 1)
                } else {
                    hit.kind.clone()
                };
                let subtitle = if cname.is_empty() {
                    hit.snippet.clone()
                } else {
                    format!("{cname}   {}", hit.snippet)
                };
                let action = if hit.is_note {
                    PaletteAction::OpenNote(hit.course_id, hit.topic_id)
                } else {
                    PaletteAction::TopicAtPage(hit.course_id, hit.topic_id, hit.page_ix)
                };
                scored.push((
                    hit.score.saturating_sub(if mode == '?' { 0 } else { 25 }),
                    4,
                    PaletteItem {
                        title: hit.title,
                        subtitle,
                        badge: loc,
                        action,
                        title_matches: Vec::new(),
                        shortcut: None,
                    },
                ));
            }
        }

        if !q.is_empty() || mode != '\0' {
            scored.sort_by(|a, b| {
                b.0.cmp(&a.0)
                    .then_with(|| a.1.cmp(&b.1))
                    .then_with(|| a.2.title.len().cmp(&b.2.title.len()))
                    .then_with(|| a.2.title.cmp(&b.2.title))
            });
            scored.truncate(50);
        }

        let mut out: Vec<PaletteItem> = scored.into_iter().map(|(_, _, item)| item).collect();
        disambiguate_palette_items(&mut out);
        out
    }

    pub fn palette_modal(&self) -> El {
        let p = palette();
        let results = self.palette_results();
        let selected = self.palette_selected.min(results.len().saturating_sub(1));
        let raw_q = self.palette_query().trim();
        let active_mode = if raw_q.starts_with('>') {
            '>'
        } else if raw_q.starts_with('@') {
            '@'
        } else if raw_q.starts_with('#') {
            '#'
        } else if raw_q.starts_with('?') {
            '?'
        } else if raw_q.starts_with('!') {
            '!'
        } else if raw_q.starts_with(':') {
            ':'
        } else {
            '\0'
        };

        let scope_chip =
            |key: &'static str, label: &'static str, mode: char, prefix: &'static str| {
                let is_active = active_mode == mode;
                motion::interactive_row(
                    row()
                        .key(key)
                        .px(9.0)
                        .py(3.5)
                        .radius(r_sm())
                        .continuous_corners()
                        .fill(if is_active {
                            tint(p.accent, 0x26)
                        } else {
                            Color::TRANSPARENT
                        })
                        .hover_fill(if is_active {
                            tint(p.accent, 0x30)
                        } else {
                            tint(p.foreground, 0x10)
                        })
                        .cursor(Cursor::Pointer)
                        .on_press_tx(move |s: &mut RustZone, tx: &mut rune::Tx| {
                            let rest = s
                                .palette_edit
                                .text
                                .trim_start()
                                .trim_start_matches(['>', '@', '#', '?', '!', ':'])
                                .trim_start()
                                .to_owned();
                            if mode == '?' && s.full_text.is_empty() && !s.full_text_indexing {
                                s.rebuild_full_text_index(false);
                            }
                            s.palette_edit.text = if prefix.is_empty() {
                                rest
                            } else if rest.is_empty() {
                                prefix.to_owned()
                            } else {
                                format!("{prefix}{rest}")
                            };
                            let end = s.palette_edit.text.len();
                            s.palette_edit.focus = end;
                            s.palette_edit.anchor = end;
                            s.palette_selected = 0;
                            s.sync_palette_theme_preview();
                            tx.focus("palette/input", false);
                        })
                        .child(
                            text(label)
                                .font(font_ui(11.5, if is_active { 600.0 } else { 500.0 }))
                                .color(if is_active {
                                    rgb(p.accent)
                                } else {
                                    rgb(p.muted)
                                }),
                        ),
                )
            };

        let scope_bar = if let Some(scope) = self.palette_stack.last() {
            let scope_label = match scope {
                PaletteScope::Course { title, .. } => title.clone(),
                PaletteScope::Themes => "Themes".to_owned(),
            };
            row()
                .w_full()
                .px(12.0)
                .py(6.0)
                .gap(8.0)
                .items_center()
                .justify_between()
                .child(
                    row()
                        .items_center()
                        .gap(6.0)
                        .min_w(0.0)
                        .grow(1.0)
                        .child(
                            motion::interactive_row(
                                row()
                                    .key("pal/scope/pop")
                                    .px(8.0)
                                    .py(3.0)
                                    .radius(r_sm())
                                    .continuous_corners()
                                    .fill(tint(p.foreground, 0x10))
                                    .hover_fill(tint(p.foreground, 0x1a))
                                    .cursor(Cursor::Pointer)
                                    .on_press_tx(|s: &mut RustZone, tx: &mut rune::Tx| {
                                        s.pop_palette_scope();
                                        tx.focus("palette/input", false);
                                    })
                                    .child(
                                        text("← Back")
                                            .font(font_ui(11.5, 500.0))
                                            .color(rgb(p.foreground)),
                                    ),
                            )
                            .shrink_by(0.0),
                        )
                        .child(
                            text(scope_label)
                                .font(font_ui(11.5, 600.0))
                                .color(rgb(p.accent))
                                .truncate(),
                        ),
                )
                .child(kbd("Esc"))
        } else {
            row()
                .w_full()
                .px(12.0)
                .py(6.0)
                .gap(4.0)
                .items_center()
                .child(scope_chip("pal/scope/all", "All", '\0', ""))
                .child(scope_chip("pal/scope/courses", "Courses", '@', "@ "))
                .child(scope_chip("pal/scope/files", "Files", '#', "# "))
                .child(scope_chip("pal/scope/text", "Inside", '?', "? "))
                .child(scope_chip("pal/scope/due", "Due", '!', "! "))
                .child(scope_chip("pal/scope/cmds", "Commands", '>', "> "))
                .child(scope_chip("pal/scope/themes", "Themes", ':', ": "))
        };

        let mut list = col().w_full().padding(6.0).gap(2.0);
        if results.is_empty() {
            let empty_msg = if active_mode == '?' {
                let inner = raw_q.trim_start_matches('?').trim();
                if self.full_text_indexing {
                    "Indexing cached files and notes…".to_owned()
                } else if self.full_text.is_empty() {
                    "No cached files indexed yet (open or sync a course to index)".to_owned()
                } else if inner.len() < 2 {
                    format!(
                        "Type 2+ characters to search inside {} indexed files and notes",
                        self.full_text.len()
                    )
                } else {
                    format!(
                        "No matches for \"{inner}\" across {} indexed files and notes",
                        self.full_text.len()
                    )
                }
            } else {
                "No matching items".to_owned()
            };
            list = list.child(col().w_full().py(32.0).center().child(caption(empty_msg)));
        } else {
            let entries = results.clone();
            list = self.windowed_rows(
                list,
                "palette/results".into(),
                (0..entries.len()).collect(),
                48.,
                |_, ix, _| format!("pal/row/{ix}"),
                move |_, ix, _| {
                    let p = palette();
                    let item = &entries[ix];
                    let active = ix == selected;
                    let act = item.action.clone();
                    let icon_name = if item.badge == "Recent" {
                        "clock"
                    } else {
                        match &item.action {
                            PaletteAction::Course(_) => "book",
                            PaletteAction::Topic(_, _)
                            | PaletteAction::TopicAtPage(_, _, _)
                            | PaletteAction::OpenNote(_, _) => "file_text",
                            PaletteAction::RebuildFullTextIndex => "search",
                            PaletteAction::Assignment(_, _) => "file_text",
                            PaletteAction::Quiz(_, _) => "clipboard-check",
                            PaletteAction::View(View::Deadlines) => "calendar",
                            PaletteAction::View(View::Announcements) => "bell",
                            PaletteAction::View(View::Grades) => "award",
                            PaletteAction::View(_) => "layers",
                            PaletteAction::Refresh => "refresh",
                            PaletteAction::Settings => "settings",
                            PaletteAction::BrowserLogin | PaletteAction::CookieModal => "key",
                            PaletteAction::ToggleSidebar | PaletteAction::ResetLayouts => "sidebar",
                            PaletteAction::PushScope(PaletteScope::Themes)
                            | PaletteAction::ApplyTheme(_) => "palette",
                            PaletteAction::PushScope(PaletteScope::Course { .. }) => "book",
                            _ => "layers",
                        }
                    };
                    let mut title_el = text(item.title.as_str())
                        .font(font_ui(13.0, if active { 600.0 } else { 500.0 }))
                        .color(rgb(p.foreground))
                        .help_when_truncated(item.title.as_str())
                        .truncate();
                    if !item.title_matches.is_empty() {
                        let spans: Vec<Span> = item
                            .title_matches
                            .iter()
                            .map(|&(s, e)| {
                                let mut sp = Span::new(s, e);
                                sp.color = Some(rgb(p.accent));
                                sp
                            })
                            .collect();
                        title_el = title_el.spans(spans);
                    }
                    row()
                        .key(format!("pal/item/{ix}"))
                        .w_full()
                        .px(10.0)
                        .py(6.5)
                        .items_center()
                        .justify_between()
                        .gap(10.0)
                        .radius(r_sm())
                        .continuous_corners()
                        .fill(if active {
                            tint(p.foreground, 0x14)
                        } else {
                            Color::TRANSPARENT
                        })
                        .cursor(Cursor::Pointer)
                        .on_hover_change(move |s: &mut RustZone, inside, _| {
                            if inside && s.palette_selected != ix {
                                s.palette_selected = ix;
                                s.sync_palette_theme_preview();
                            }
                        })
                        .on_press(move |s: &mut RustZone| s.run_palette_action(act.clone()))
                        .child(
                            row()
                                .grow(1.0)
                                .min_w(0.0)
                                .items_center()
                                .gap(10.0)
                                .child(
                                    icon(
                                        icon_name,
                                        14.0,
                                        if active { rgb(p.accent) } else { rgb(p.muted) },
                                    )
                                    .shrink_by(0.0),
                                )
                                .child(
                                    col().grow(1.0).min_w(0.0).gap(1.0).child(title_el).child(
                                        text(item.subtitle.as_str())
                                            .font(font_ui(11.5, 400.0))
                                            .color(rgb(p.muted))
                                            .truncate()
                                            .help_when_truncated(item.subtitle.as_str()),
                                    ),
                                ),
                        )
                        .child(
                            row()
                                .items_center()
                                .gap(6.0)
                                .shrink_by(0.0)
                                .child(
                                    text(item.badge.as_str())
                                        .font(font_mono(10.5, if active { 600.0 } else { 500.0 }))
                                        .color(if active { rgb(p.accent) } else { rgb(p.muted) }),
                                )
                                .child(if let Some(sc) = item.shortcut {
                                    kbd(sc)
                                } else {
                                    el()
                                })
                                .child(if active { kbd("↵") } else { el() }),
                        )
                },
            );
        }

        let footer = row()
            .w_full()
            .px(12.0)
            .py(7.0)
            .items_center()
            .justify_between()
            .fill(rgb(p.sidebar))
            .child(
                row()
                    .items_center()
                    .gap(12.0)
                    .child(
                        row()
                            .items_center()
                            .gap(5.0)
                            .child(kbd("↑↓"))
                            .child(caption("Navigate")),
                    )
                    .child(
                        row()
                            .items_center()
                            .gap(5.0)
                            .child(kbd("↵"))
                            .child(caption("Open")),
                    ),
            )
            .child(if results.is_empty() {
                el()
            } else {
                caption(format!("{} / {}", selected + 1, results.len()))
            })
            .child(
                row()
                    .items_center()
                    .gap(5.0)
                    .child(kbd("Esc"))
                    .child(caption("Close")),
            );

        let (rim_top, rim_bot) = crate::ui::rim_colors();
        let card = col()
            .key("modal/palette-card")
            .w_full()
            .max_w(580.0)
            .radius(r_lg())
            .continuous_corners()
            .clip_rounded(r_lg())
            .fill(rgb(p.panel))
            .border_gradient(1.0, rim_top, rim_bot)
            .box_shadow(modal_shadow())
            .transition(motion::modal_transition())
            .transition_motion(motion::pop(), motion::snappy())
            .child(
                row()
                    .w_full()
                    .px(14.0)
                    .py(11.0)
                    .items_center()
                    .gap(10.0)
                    .child(icon("search", 15.0, rgb(p.accent)))
                    .child(
                        text_input(&self.palette_edit, font_ui(14.0, 400.0))
                            .key("palette/input")
                            .label("Command palette search")
                            .single_line()
                            .grow(1.0)
                            .color(rgb(p.foreground))
                            .placeholder(
                                "Search courses, files, deadlines, or commands…",
                                rgb(p.muted),
                            )
                            .on_edit(|s: &mut RustZone| &mut s.palette_edit)
                            .on_submit(|s: &mut RustZone, tx: &mut rune::Tx| {
                                let results = s.palette_results();
                                let ix = s.palette_selected.min(results.len().saturating_sub(1));
                                if let Some(item) = results.get(ix) {
                                    let action = item.action.clone();
                                    s.run_palette_action(action);
                                    tx.blur();
                                }
                            }),
                    )
                    .child(kbd("Esc")),
            )
            .child(h_divider())
            .child(scope_bar)
            .child(h_divider())
            .child(
                col()
                    .key("scroll/palette")
                    .w_full()
                    .min_h(0.0)
                    .max_h(340.0)
                    .scroll(scroll_spec())
                    .scroll_edge_fade(16.0)
                    .scroll_margin(20.0)
                    .child(list),
            )
            .child(h_divider())
            .child(footer);

        let dimmer = if cfg!(target_os = "android") {
            Color::BLACK.alpha(0.66)
        } else {
            Color::BLACK.alpha(0.56)
        };
        RustZone::with_ui_zoom(
            col()
                .key("modal/palette")
                .on_key_preview(|s: &mut RustZone, ev, tx| s.on_key_preview(ev, tx))
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .px(16.0)
                .py(16.0)
                .items_center()
                .fill(dimmer)
                .transition(motion::backdrop_transition())
                .transition_motion(motion::snappy(), motion::snappy())
                .modal(true, |s: &mut RustZone| {
                    if !s.pop_palette_scope() {
                        s.close_palette(None);
                    }
                })
                .child(el().h(56.0).shrink_by(0.0))
                .child(card),
        )
    }

    fn zoom_setting(&self) -> El {
        let p = palette();
        let percent = self
            .zoom_slider_draft
            .unwrap_or(self.ui_zoom.target() * 100.0);
        let value_label = format!("{percent:.0}%");

        col()
            .w_full()
            .gap(6.0)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        text("App zoom")
                            .font(font_ui(13.0, 600.0))
                            .color(rgb(p.foreground)),
                    )
                    .child(
                        row()
                            .items_center()
                            .gap(6.0)
                            .child(
                                text(value_label.clone())
                                    .font(font_ui(12.5, 600.0))
                                    .color(rgb(p.foreground)),
                            )
                            .child(
                                icon_button(
                                    "settings/zoom-reset",
                                    "refresh",
                                    "Reset app zoom to 100%",
                                )
                                .on_press_tx(|s: &mut RustZone, tx| s.set_settings_zoom(1.0, tx)),
                            ),
                    ),
            )
            .child(crate::syntax::slider(
                "settings/app-zoom",
                percent,
                crate::zoom::MIN * 100.0,
                crate::zoom::MAX * 100.0,
                1.0,
                rgb(p.foreground),
                false,
                |s: &mut RustZone, percent, done, tx| {
                    // Keep the slider's layout stable until the pointer is released.
                    if done {
                        s.set_settings_zoom(percent / 100.0, tx);
                    } else {
                        s.zoom_slider_draft = Some(percent);
                    }
                },
            ))
    }

    fn set_settings_zoom(&mut self, scale: f32, tx: &mut rune::Tx) {
        self.zoom_slider_draft = None;
        self.ui_zoom = crate::zoom::UiZoom::new(scale);
        self.save_ui_zoom();
        tx.instant();
    }

    fn font_choices(&self) -> Vec<FontChoice> {
        let query = self.font_override_edit.text.trim().to_lowercase();
        let mut choices = Vec::new();
        for (i, family) in BUILTIN_FONTS.iter().enumerate() {
            if query.is_empty()
                || font_label(*family).to_lowercase().contains(&query)
                || family.is_some_and(|f| f.contains(&query))
            {
                choices.push(FontChoice::Builtin(i));
            }
        }
        for (i, name) in self.available_fonts.iter().enumerate() {
            if !BUILTIN_FONTS.contains(&Some(name.as_str()))
                && (query.is_empty()
                    || self.font_search_names.get(i).map_or_else(
                        || name.to_lowercase().contains(&query),
                        |name| name.contains(&query),
                    ))
            {
                choices.push(FontChoice::Installed(i));
            }
        }
        if query.is_empty()
            && self.state.ui_font_override.is_some()
            && let Some(pos) = choices
                .iter()
                .position(|item| item.family(self) == self.state.ui_font_override.as_deref())
        {
            choices[..=pos].rotate_right(1);
        }
        choices
    }

    fn close_font_picker(&mut self) {
        self.font_dropdown_open = false;
        self.font_override_edit.clear();
        self.font_cursor = None;
    }

    pub(crate) fn font_picker_key(&mut self, event: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
        use rune::Key;
        if event.key == Key::Escape {
            self.close_font_picker();
            tx.blur();
            return true;
        }
        if !matches!(event.key, Key::Up | Key::Down | Key::Enter) {
            return false;
        }
        if event.key == Key::Enter
            && tx
                .focused()
                .is_some_and(|key| key != "settings/font-search")
        {
            return false;
        }
        let choices = self.font_choices();
        if choices.is_empty() {
            return true;
        }
        let pos = match event.key {
            Key::Up => self.font_cursor.unwrap_or(1).saturating_sub(1),
            Key::Down => self.font_cursor.map_or(0, |i| i + 1),
            _ => {
                if let Some(item) = self
                    .font_cursor
                    .or_else(|| (!self.font_override_edit.text.trim().is_empty()).then_some(0))
                    .and_then(|i| choices.get(i))
                {
                    self.set_ui_font_override(item.family(self).map(str::to_owned));
                    tx.blur();
                }
                return true;
            }
        }
        .min(choices.len() - 1);
        self.font_cursor = Some(pos);
        tx.scroll_into_view(choices[pos].key());
        true
    }

    fn font_picker(&self, mobile: bool) -> El {
        let p = palette();
        let choices = self.font_choices();
        let count = choices.len();
        // A new query should always start at the first match, even after a long scroll.
        let scroll_key = if self.font_override_edit.text.is_empty() {
            "scroll/font-list".to_owned()
        } else {
            format!("scroll/font-list/{}", self.font_override_edit.text)
        };
        let mut search = row()
            .w_full()
            .items_center()
            .gap(10.)
            .px(12.)
            .h(if mobile { 46. } else { 40. })
            .radius(r_md())
            .fill(rgb(p.background))
            .border(1., divider_color())
            .child(icon("search", 15., rgb(p.muted)))
            .child(
                text_input(&self.font_override_edit, font_ui(14., 400.))
                    .key("settings/font-search")
                    .label("Search fonts")
                    .single_line()
                    .min_w(0.)
                    .grow(1.)
                    .color(rgb(p.foreground))
                    .placeholder("Search fonts", rgb(p.muted))
                    .on_edit(|s: &mut RustZone| {
                        s.font_cursor = None;
                        &mut s.font_override_edit
                    }),
            );
        if !self.font_override_edit.text.is_empty() {
            search = search.child(
                icon_button("font/clear", "close", "Clear search").on_press_tx(
                    |s: &mut RustZone, tx: &mut rune::Tx| {
                        s.font_override_edit.clear();
                        s.font_cursor = None;
                        tx.focus("settings/font-search", false);
                    },
                ),
            );
        }
        let list = if count == 0 {
            col()
                .key("font/empty")
                .w_full()
                .py(36.)
                .center()
                .gap(10.)
                .child(caption("No matching fonts"))
                .child(button("font/reset-search", "Show all fonts").on_press(
                    |s: &mut RustZone| {
                        s.font_override_edit.clear();
                        s.font_cursor = None;
                    },
                ))
        } else {
            self.windowed_rows(
                col().w_full().gap(4.),
                "font-opt/list".into(),
                choices,
                if mobile { 76. } else { 58. },
                |_, _, item| item.key(),
                move |s, pos, item| {
                    let p = palette();
                    let family = item.family(s);
                    let active = family == s.state.ui_font_override.as_deref();
                    let label = font_label(family);
                    let cursor = s.font_cursor == Some(pos);
                    let preview = if let Some(name) = family {
                        text("Aa Bb Cc   0123456789")
                            .font(font_ui(16., 400.).family(crate::ui::resolve_ui_family(name)))
                    } else {
                        text("Follow system settings").font(font_ui(12., 400.))
                    }
                    .color(tint(p.foreground, 0xc8))
                    .min_w(0.)
                    .truncate();
                    let name = text(label)
                        .font(font_ui(13., 550.))
                        .color(rgb(if active { p.accent } else { p.foreground }))
                        .min_w(0.);
                    let content = if mobile {
                        col()
                            .gap(5.)
                            .child(name.w_full().wrap())
                            .child(preview.w_full())
                    } else {
                        row()
                            .items_center()
                            .gap(16.)
                            .child(name.w(0.).grow(1.).wrap())
                            .child(preview.w(0.).grow(1.))
                    };
                    let target = family.map(str::to_owned);
                    row()
                        .key(item.key())
                        .role("button")
                        .label(label)
                        .focusable(true)
                        .w_full()
                        .min_h(if mobile { 72. } else { 54. })
                        .px(12.)
                        .py(9.)
                        .radius(r_md())
                        .items_center()
                        .gap(10.)
                        .fill(if active {
                            tint(p.accent, 0x1a)
                        } else {
                            Color::TRANSPARENT
                        })
                        .border(
                            1.,
                            if cursor {
                                rgb(p.accent)
                            } else {
                                Color::TRANSPARENT
                            },
                        )
                        .hover_fill(rgb(p.raised))
                        .cursor(Cursor::Pointer)
                        .child(content.grow(1.).min_w(0.))
                        .child(if active {
                            icon("check", 17., rgb(p.accent))
                        } else {
                            el().size(17., 17.)
                        })
                        .on_press_tx(move |s: &mut RustZone, tx: &mut rune::Tx| {
                            tx.blur();
                            s.set_ui_font_override(target.clone());
                        })
                },
            )
        };
        col()
            .w_full()
            .grow(1.)
            .min_h(0.)
            .child(
                col()
                    .w_full()
                    .padding(14.)
                    .gap(12.)
                    .child(
                        row()
                            .w_full()
                            .gap(10.)
                            .items_center()
                            .child(
                                icon_button("font/back", "back", "Back to Appearance")
                                    .size(42., 42.)
                                    .on_press_tx(|s: &mut RustZone, tx: &mut rune::Tx| {
                                        tx.blur();
                                        s.close_font_picker();
                                    }),
                            )
                            .child(
                                text("Choose font")
                                    .font(font_ui(16., 650.))
                                    .color(rgb(p.foreground))
                                    .grow(1.),
                            )
                            .child(pill(count.to_string(), p.accent)),
                    )
                    .child(search),
            )
            .child(h_divider())
            .child(
                col()
                    .key(scroll_key)
                    .w_full()
                    .min_h(0.)
                    .grow(1.)
                    .padding(8.)
                    .scroll(scroll_spec())
                    .child(list),
            )
    }

    pub fn settings_modal(&self, is_mobile: bool) -> El {
        let p = palette();
        let (rim_top, rim_bot) = crate::ui::rim_colors();
        let card = col()
            .key("modal/settings-card")
            .w_full()
            .max_w(660.0)
            .h_full()
            .radius(r_lg())
            .continuous_corners()
            .clip_rounded(r_lg())
            .fill(rgb(p.panel))
            .border_gradient(1.0, rim_top, rim_bot)
            .box_shadow(modal_shadow())
            .transition(motion::modal_transition())
            .transition_motion(motion::pop(), motion::snappy());
        let card = if is_mobile && self.font_dropdown_open {
            card
        } else {
            card.max_h(540.)
        };
        if self.font_dropdown_open {
            return modal_backdrop(
                "modal/settings",
                |s| s.close_font_picker(),
                card.child(self.font_picker(is_mobile)),
            );
        }
        let tab = self.settings_tab;

        let tab_btn = |ix: usize, ic: &str, label: &str| {
            let active = tab == ix;
            let fg = if active {
                contrast_text(p.accent)
            } else {
                rgb(p.muted)
            };
            motion::interactive(
                row()
                    .key(format!("settings/tab/{ix}"))
                    .px(10.0)
                    .py(5.0)
                    .items_center()
                    .gap(6.0)
                    .radius(r_pill())
                    .continuous_corners()
                    .fill(if active {
                        rgb(p.accent)
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover_fill(if active {
                        rgb(p.accent)
                    } else {
                        tint(p.foreground, 0x12)
                    })
                    .motion(motion::snappy())
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut RustZone| s.settings_tab = ix)
                    .child(icon(ic, 12.5, fg))
                    .child(
                        text(label)
                            .font(font_ui(12.0, if active { 600.0 } else { 500.0 }))
                            .color(fg),
                    ),
            )
        };

        let body = match tab {
            0 => {
                // ── Appearance Tab ───────────────────────────────────────────
                let render_theme_tile =
                    |key: String,
                     label: String,
                     bg: u32,
                     acc: u32,
                     grn: u32,
                     active: bool,
                     target: Option<String>| {
                        motion::interactive(
                            row()
                                .key(key)
                                .grow(1.0)
                                .min_w(0.0)
                                .px(10.0)
                                .py(8.0)
                                .items_center()
                                .justify_between()
                                .gap(8.0)
                                .radius(r_sm())
                                .continuous_corners()
                                .fill(if active {
                                    tint(p.accent, 0x22)
                                } else {
                                    rgb(p.background)
                                })
                                .border(
                                    1.0,
                                    if active {
                                        rgb(p.accent)
                                    } else {
                                        divider_subtle()
                                    },
                                )
                                .hover_fill(rgb(p.raised))
                                .cursor(Cursor::Pointer)
                                .on_press(move |s: &mut RustZone| {
                                    s.set_theme_override(target.clone())
                                })
                                .child(
                                    text(label)
                                        .font(font_ui(12.0, if active { 600.0 } else { 500.0 }))
                                        .color(rgb(p.foreground))
                                        .grow(1.0)
                                        .min_w(0.0)
                                        .truncate(),
                                )
                                .child(
                                    row()
                                        .items_center()
                                        .gap(3.0)
                                        .child(
                                            el().size(9.0, 9.0)
                                                .radius(5.0)
                                                .fill(rgb(bg))
                                                .border(1.0, tint(p.foreground, 0x30)),
                                        )
                                        .child(el().size(9.0, 9.0).radius(5.0).fill(rgb(acc)))
                                        .child(el().size(9.0, 9.0).radius(5.0).fill(rgb(grn))),
                                ),
                        )
                    };

                // Built-in themes (System + 8 curated built-in palettes) in a strict 3-col grid
                let mut builtin_tiles: Vec<El> = Vec::new();
                builtin_tiles.push(render_theme_tile(
                    "theme/auto".into(),
                    "System".into(),
                    p.background,
                    p.accent,
                    p.green,
                    self.state.theme_override.is_none(),
                    None,
                ));
                let fallback_themes;
                let theme_entries: &[theme::ThemeEntry] = if self.available_themes.is_empty() {
                    fallback_themes = theme::builtin_theme_entries();
                    &fallback_themes
                } else {
                    &self.available_themes
                };
                for entry in theme_entries.iter().filter(|e| e.builtin) {
                    let active = self.state.theme_override.as_deref() == Some(entry.name.as_str());
                    builtin_tiles.push(render_theme_tile(
                        format!("theme/{}", entry.name),
                        entry.name.clone(),
                        entry.background,
                        entry.accent,
                        entry.green,
                        active,
                        Some(entry.name.clone()),
                    ));
                }

                let theme_cols = if is_mobile { 2 } else { 3 };
                let mut builtin_grid = col().w_full().gap(8.0);
                let mut iter = builtin_tiles.into_iter();
                loop {
                    let mut r = row().w_full().gap(8.0);
                    let mut count = 0;
                    for _ in 0..theme_cols {
                        if let Some(tile) = iter.next() {
                            r = r.child(tile);
                            count += 1;
                        }
                    }
                    if count == 0 {
                        break;
                    }
                    for _ in count..theme_cols {
                        r = r.child(el().grow(1.0).min_w(0.0));
                    }
                    builtin_grid = builtin_grid.child(r);
                }

                // Optional Omarchy themes on disk
                let omarchy_entries: Vec<_> = self
                    .available_themes
                    .iter()
                    .filter(|e| !e.builtin)
                    .collect();
                let omarchy_section = if !omarchy_entries.is_empty() {
                    let mut grid = col().w_full().gap(8.0);
                    for chunk in omarchy_entries.chunks(theme_cols) {
                        let mut r = row().w_full().gap(8.0);
                        for entry in chunk {
                            let active =
                                self.state.theme_override.as_deref() == Some(entry.name.as_str());
                            r = r.child(render_theme_tile(
                                format!("theme/omarchy/{}", entry.name),
                                entry.name.clone(),
                                entry.background,
                                entry.accent,
                                entry.green,
                                active,
                                Some(entry.name.clone()),
                            ));
                        }
                        for _ in chunk.len()..theme_cols {
                            r = r.child(el().grow(1.0).min_w(0.0));
                        }
                        grid = grid.child(r);
                    }
                    col()
                        .w_full()
                        .gap(8.0)
                        .child(caption("Omarchy"))
                        .child(grid)
                } else {
                    el()
                };

                let font_row = row()
                    .w_full()
                    .items_center()
                    .gap(8.)
                    .child(icon("type", 14., rgb(p.muted)))
                    .child(
                        text("Font")
                            .font(font_ui(13., 600.))
                            .color(rgb(p.foreground)),
                    )
                    .child(el().grow(1.))
                    .child(
                        row()
                            .key("settings/font-dropdown-trigger")
                            .role("button")
                            .focusable(true)
                            .label("Choose interface font")
                            .min_w(0.)
                            .max_w(300.)
                            .grow(2.)
                            .h(if is_mobile { 46. } else { 38. })
                            .px(12.)
                            .items_center()
                            .gap(8.)
                            .radius(r_md())
                            .fill(rgb(p.background))
                            .border(1., divider_color())
                            .hover_fill(rgb(p.raised))
                            .cursor(Cursor::Pointer)
                            .on_press_tx(move |s: &mut RustZone, tx: &mut rune::Tx| {
                                s.font_dropdown_open = true;
                                s.font_cursor = None;
                                s.font_override_edit.clear();
                                if !is_mobile {
                                    tx.focus_when_shown("settings/font-search", false);
                                }
                            })
                            .child(
                                text(font_label(self.state.ui_font_override.as_deref()))
                                    .font(font_ui(13., 500.))
                                    .color(rgb(p.foreground))
                                    .grow(1.)
                                    .min_w(0.)
                                    .truncate(),
                            )
                            .child(icon("chevron", 14., rgb(p.accent))),
                    );

                let size_row = row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        row()
                            .items_center()
                            .gap(7.0)
                            .child(icon("type", 14.0, rgb(p.muted)))
                            .child(
                                text("Size")
                                    .font(font_ui(13.0, 600.0))
                                    .color(rgb(p.foreground)),
                            ),
                    )
                    .child(
                        row()
                            .items_center()
                            .gap(6.0)
                            .child(
                                button("settings/font-minus", "−")
                                    .on_press(|s: &mut RustZone| s.adjust_ui_font_size(-1.0)),
                            )
                            .child(
                                el().w(48.0).center().child(
                                    text(format!("{:.0}px", palette().font_size))
                                        .font(font_ui(12.5, 600.0))
                                        .color(rgb(p.foreground)),
                                ),
                            )
                            .child(
                                button("settings/font-plus", "+")
                                    .on_press(|s: &mut RustZone| s.adjust_ui_font_size(1.0)),
                            )
                            .child(
                                icon_button("settings/font-reset", "refresh", "Reset font size")
                                    .on_press(|s: &mut RustZone| s.reset_ui_font_size()),
                            ),
                    );

                let motion_row = col()
                    .w_full()
                    .gap(6.0)
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(10.0)
                            .child(
                                text("Transitions")
                                    .font(font_ui(13.0, 600.0))
                                    .color(rgb(p.foreground)),
                            )
                            .child(
                                row()
                                    .items_center()
                                    .gap(6.0)
                                    .child(
                                        if !self.state.reduced_motion {
                                            button_accent("settings/motion-crisp", "Crisp")
                                        } else {
                                            button("settings/motion-crisp", "Crisp")
                                        }
                                        .on_press(
                                            |s: &mut RustZone| {
                                                s.state.reduced_motion = false;
                                                motion::set_reduced_motion(false);
                                                s.state.save();
                                            },
                                        ),
                                    )
                                    .child(
                                        if self.state.reduced_motion {
                                            button_accent("settings/motion-instant", "Instant")
                                        } else {
                                            button("settings/motion-instant", "Instant")
                                        }
                                        .on_press(
                                            |s: &mut RustZone| {
                                                s.state.reduced_motion = true;
                                                motion::set_reduced_motion(true);
                                                s.state.save();
                                            },
                                        ),
                                    ),
                            ),
                    )
                    .child(
                        caption(if self.state.reduced_motion {
                            "Instant (zero-latency UI, no spring transitions)"
                        } else {
                            "Crisp (snappy, low-latency transitions)"
                        })
                        .w_full()
                        .wrap(),
                    );

                col()
                    .w_full()
                    .padding(20.0)
                    .gap(16.0)
                    .child(font_row)
                    .child(h_divider())
                    .child(size_row)
                    .child(h_divider())
                    .child(self.zoom_setting())
                    .child(h_divider())
                    .child(motion_row)
                    .child(h_divider())
                    .child(
                        col()
                            .w_full()
                            .gap(10.0)
                            .child(
                                row()
                                    .items_center()
                                    .gap(7.0)
                                    .child(icon("star", 14.0, rgb(p.accent)))
                                    .child(
                                        text("Theme")
                                            .font(font_ui(13.0, 600.0))
                                            .color(rgb(p.foreground)),
                                    ),
                            )
                            .child(builtin_grid)
                            .child(omarchy_section),
                    )
            }
            1 => {
                // ── Account Tab ──────────────────────────────────────────────
                let is_dmu = crate::instance::dmu();
                let sign_in_label = if cfg!(target_os = "android") {
                    if is_dmu {
                        "DMU SSO sign-in"
                    } else {
                        "SSO sign-in"
                    }
                } else {
                    "Browser sign-in"
                };

                let mut tab = col()
                    .w_full()
                    .padding(if is_mobile { 14.0 } else { 20.0 })
                    .gap(14.0);

                if is_dmu {
                    let username_box = row()
                        .w_full()
                        .grow(1.0)
                        .min_w(0.0)
                        .px(10.0)
                        .py(8.0)
                        .items_center()
                        .gap(8.0)
                        .radius(r_sm())
                        .fill(rgb(p.background))
                        .border(1.0, divider_color())
                        .child(icon("people", 14.0, rgb(p.muted)))
                        .child(
                            text_input(&self.cred_username_edit, font_ui(13.0, 400.0))
                                .key("settings/username")
                                .label("DMU username or email")
                                .single_line()
                                .grow(1.0)
                                .min_w(0.0)
                                .color(rgb(p.foreground))
                                .placeholder("Username or email", rgb(p.muted))
                                .on_edit(|s: &mut RustZone| &mut s.cred_username_edit),
                        );
                    let password_box = row()
                        .w_full()
                        .grow(1.0)
                        .min_w(0.0)
                        .px(10.0)
                        .py(8.0)
                        .items_center()
                        .gap(8.0)
                        .radius(r_sm())
                        .fill(rgb(p.background))
                        .border(1.0, divider_color())
                        .child(icon("lock", 14.0, rgb(p.muted)))
                        .child(
                            text_input(&self.cred_password_edit, font_ui(13.0, 400.0))
                                .key("settings/password")
                                .label("DMU password")
                                .single_line()
                                .secure()
                                .grow(1.0)
                                .min_w(0.0)
                                .color(rgb(p.foreground))
                                .placeholder("Password", rgb(p.muted))
                                .on_edit(|s: &mut RustZone| &mut s.cred_password_edit),
                        );
                    let inputs = if is_mobile {
                        col()
                            .w_full()
                            .gap(10.0)
                            .child(username_box)
                            .child(password_box)
                    } else {
                        row()
                            .w_full()
                            .gap(10.0)
                            .child(username_box)
                            .child(password_box)
                    };

                    let save_label = if self.auth_in_progress {
                        "Signing in…"
                    } else if self.keyring_available {
                        "Save & Sign in"
                    } else {
                        "Sign in"
                    };

                    let status_badge = if self.has_saved_credentials {
                        "Saved"
                    } else {
                        "Not saved"
                    };

                    let primary_action = if self.auth_in_progress {
                        let btn = button_icon("settings/cancel-login", "close", "Cancel")
                            .on_press(|s: &mut RustZone| s.cancel_browser_login());
                        if is_mobile {
                            btn.w_full().justify_center()
                        } else {
                            btn
                        }
                    } else {
                        let btn = button_accent("settings/save-creds", save_label)
                            .on_press(|s: &mut RustZone| s.save_dmu_credentials());
                        if is_mobile {
                            btn.w_full().justify_center()
                        } else {
                            btn
                        }
                    };

                    tab = tab.child(
                        row()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                row()
                                    .items_center()
                                    .gap(7.0)
                                    .child(icon("key", 14.5, rgb(p.accent)))
                                    .child(
                                        text("DMU Auto Sign-in")
                                            .font(font_ui(13.5, 600.0))
                                            .color(rgb(p.foreground)),
                                    ),
                            )
                            .child(pill(
                                status_badge,
                                if self.has_saved_credentials {
                                    p.green
                                } else {
                                    p.muted
                                },
                            )),
                    );

                    if !self.keyring_available {
                        tab = tab.child(
                            text("Install secret-tool to save credentials")
                                .font(font_ui(12.0, 400.0))
                                .color(rgb(p.muted)),
                        );
                    }

                    tab = tab.child(inputs);

                    if let Some(err) = &self.settings_account_error {
                        tab = tab.child(
                            col()
                                .w_full()
                                .padding(10.0)
                                .radius(r_sm())
                                .fill(tint(p.red, 0x22))
                                .border(1.0, tint(p.red, 0x55))
                                .child(
                                    text(err.as_str())
                                        .w_full()
                                        .font(font_ui(12.0, 500.0))
                                        .color(rgb(p.red))
                                        .wrap(),
                                ),
                        );
                    }

                    tab = tab.child(primary_action);
                } else {
                    tab = tab.child(
                        row()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                row()
                                    .items_center()
                                    .gap(7.0)
                                    .child(icon("key", 14.5, rgb(p.accent)))
                                    .child(
                                        text("Institution Sign-in")
                                            .font(font_ui(13.5, 600.0))
                                            .color(rgb(p.foreground)),
                                    ),
                            )
                            .child(pill(crate::instance::host(), p.muted)),
                    );

                    if let Some(err) = &self.settings_account_error {
                        tab = tab.child(
                            col()
                                .w_full()
                                .padding(10.0)
                                .radius(r_sm())
                                .fill(tint(p.red, 0x22))
                                .border(1.0, tint(p.red, 0x55))
                                .child(
                                    text(err.as_str())
                                        .w_full()
                                        .font(font_ui(12.0, 500.0))
                                        .color(rgb(p.red))
                                        .wrap(),
                                ),
                        );
                    }

                    let primary_action = if self.auth_in_progress {
                        let btn = button_icon("settings/cancel-login", "close", "Cancel")
                            .on_press(|s: &mut RustZone| s.cancel_browser_login());
                        if is_mobile {
                            btn.w_full().justify_center()
                        } else {
                            btn
                        }
                    } else {
                        let btn = button_accent("settings/browser-login", sign_in_label)
                            .on_press(|s: &mut RustZone| s.start_browser_login_fresh());
                        if is_mobile {
                            btn.w_full().justify_center()
                        } else {
                            btn
                        }
                    };
                    tab = tab.child(primary_action);
                }

                let browser_btn = button_icon(
                    "settings/browser-login",
                    "external",
                    if is_mobile { "Browser" } else { sign_in_label },
                )
                .on_press(move |s: &mut RustZone| {
                    if is_mobile {
                        s.settings_modal = false;
                    }
                    s.start_browser_login_fresh();
                });

                let setup_btn = button_icon("settings/onboarding", "star", "Setup")
                    .on_press(|s: &mut RustZone| s.open_onboarding());

                let clear_btn = button_icon("settings/clear-creds", "trash", "Clear")
                    .on_press(|s: &mut RustZone| s.clear_dmu_credentials());

                let sign_out_btn = button_icon("settings/sign-out", "lock", "Sign out")
                    .on_press(|s: &mut RustZone| s.sign_out());

                let footer_actions = if is_mobile {
                    let mut grid = col().w_full().gap(8.0);
                    if is_dmu {
                        grid = grid.child(
                            row()
                                .w_full()
                                .gap(8.0)
                                .child(browser_btn.grow(1.0).min_w(0.0).justify_center())
                                .child(setup_btn.grow(1.0).min_w(0.0).justify_center()),
                        );
                        if self.has_saved_credentials {
                            grid = grid.child(
                                row()
                                    .w_full()
                                    .gap(8.0)
                                    .child(clear_btn.grow(1.0).min_w(0.0).justify_center())
                                    .child(sign_out_btn.grow(1.0).min_w(0.0).justify_center()),
                            );
                        } else {
                            grid = grid.child(sign_out_btn.w_full().justify_center());
                        }
                    } else {
                        grid = grid.child(
                            row()
                                .w_full()
                                .gap(8.0)
                                .child(setup_btn.grow(1.0).min_w(0.0).justify_center())
                                .child(sign_out_btn.grow(1.0).min_w(0.0).justify_center()),
                        );
                    }
                    grid
                } else {
                    let mut left = row().gap(8.0);
                    if is_dmu {
                        left = left.child(browser_btn);
                    }
                    left = left.child(setup_btn);

                    let mut right = row().gap(8.0);
                    if is_dmu && self.has_saved_credentials {
                        right = right.child(clear_btn);
                    }
                    right = right.child(sign_out_btn);

                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(left)
                        .child(right)
                };

                tab.child(h_divider()).child(footer_actions)
            }
            _ => {
                // ── Storage Tab ──────────────────────────────────────────────
                col()
                    .w_full()
                    .padding(20.0)
                    .gap(14.0)
                    .child(
                        row()
                            .w_full()
                            .px(14.0)
                            .py(12.0)
                            .items_center()
                            .justify_between()
                            .radius(r_md())
                            .fill(rgb(p.background))
                            .border(1.0, divider_subtle())
                            .child(
                                row()
                                    .items_center()
                                    .gap(10.0)
                                    .child(icon("layers", 16.0, rgb(p.accent)))
                                    .child(
                                        col()
                                            .gap(2.0)
                                            .child(
                                                text("Cached files & previews")
                                                    .font(font_ui(13.0, 600.0))
                                                    .color(rgb(p.foreground)),
                                            )
                                            .child(caption(cache::format_bytes(
                                                self.cache_stats.previews_bytes
                                                    + self.cache_stats.resources_bytes,
                                            ))),
                                    ),
                            )
                            .child(
                                button_icon(
                                    "settings/clear-cache",
                                    "trash",
                                    if self.clearing_file_cache {
                                        "Clearing…"
                                    } else {
                                        "Clear"
                                    },
                                )
                                .on_press(|s: &mut RustZone| s.clear_file_cache()),
                            ),
                    )
                    .child(
                        row()
                            .w_full()
                            .px(14.0)
                            .py(12.0)
                            .items_center()
                            .justify_between()
                            .radius(r_md())
                            .fill(rgb(p.background))
                            .border(1.0, divider_subtle())
                            .child(
                                row()
                                    .items_center()
                                    .gap(10.0)
                                    .child(icon("download", 16.0, rgb(p.green)))
                                    .child(
                                        col()
                                            .gap(2.0)
                                            .child(
                                                text("Downloads")
                                                    .font(font_ui(13.0, 600.0))
                                                    .color(rgb(p.foreground)),
                                            )
                                            .child(caption(cache::format_bytes(
                                                self.cache_stats.downloads_bytes,
                                            ))),
                                    ),
                            )
                            .child(
                                icon_button(
                                    "settings/open-downloads",
                                    "folder_open",
                                    "Open Downloads folder",
                                )
                                .on_press(|_: &mut RustZone| {
                                    let dir = cache::downloads_dir();
                                    let _ = std::fs::create_dir_all(&dir);
                                    let _ = crate::platform::open_target(&dir);
                                }),
                            ),
                    )
                    .child({
                        let card = col()
                            .w_full()
                            .px(14.0)
                            .py(12.0)
                            .gap(10.0)
                            .radius(r_md())
                            .fill(rgb(p.background))
                            .border(1.0, divider_subtle());
                        if crate::updater::updates_managed_by_package() {
                            card.child(caption(crate::updater::PACKAGE_UPDATE_MESSAGE))
                        } else {
                            card.child({
                                let update_info = row()
                                    .items_center()
                                    .gap(10.0)
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .child(icon("refresh", 16.0, rgb(p.accent)))
                                    .child(
                                        col()
                                            .grow(1.0)
                                            .min_w(0.0)
                                            .gap(2.0)
                                            .child(
                                                text(format!(
                                                    "Updates (v{})",
                                                    crate::updater::CURRENT_VERSION
                                                ))
                                                .font(font_ui(13.0, 600.0))
                                                .color(rgb(p.foreground)),
                                            )
                                            .child(
                                                text(self.update_status.as_deref().unwrap_or(
                                                    "Check GitHub Releases for new versions",
                                                ))
                                                .w_full()
                                                .font(font_ui(12.0, 400.0))
                                                .color(rgb(p.muted))
                                                .wrap(),
                                            ),
                                    );
                                let update_btn = if let Some(info) = &self.update_available {
                                    let label = if self.update_installing {
                                        "Updating…".to_owned()
                                    } else {
                                        format!("Update to v{}", info.version)
                                    };
                                    button_accent("settings/install-update", label)
                                        .on_press(|s: &mut RustZone| s.install_available_update())
                                } else {
                                    let label = if self.update_checking {
                                        "Checking…"
                                    } else {
                                        "Check for Updates"
                                    };
                                    button_icon("settings/check-updates", "refresh", label)
                                        .on_press(|s: &mut RustZone| s.check_for_updates(true))
                                };
                                let header = if is_mobile {
                                    col()
                                        .w_full()
                                        .gap(10.0)
                                        .child(update_info.w_full())
                                        .child(update_btn.w_full().justify_center())
                                } else {
                                    row()
                                        .w_full()
                                        .items_center()
                                        .justify_between()
                                        .gap(10.0)
                                        .child(update_info)
                                        .child(update_btn)
                                };
                                if self.update_installing {
                                    let prog = self.update_progress.as_ref();
                                    let label = prog
                                        .map(|pr| pr.stage.as_str())
                                        .unwrap_or("Installing update…");
                                    let detail = prog.and_then(|pr| match pr.total {
                                        Some(t) if pr.downloaded > 0 => Some(format!(
                                            "{} / {}",
                                            cache::format_bytes(pr.downloaded),
                                            cache::format_bytes(t)
                                        )),
                                        _ if pr.downloaded > 0 => {
                                            Some(cache::format_bytes(pr.downloaded))
                                        }
                                        _ => None,
                                    });
                                    let frac = prog.and_then(|pr| pr.fraction);
                                    col().w_full().gap(10.0).child(header).child(
                                        crate::ui::progress_card(
                                            "settings/update-progress",
                                            label,
                                            detail.as_deref(),
                                            frac,
                                            true,
                                        ),
                                    )
                                } else {
                                    header
                                }
                            })
                            .child(
                                row()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .child(caption("Automatically check on startup"))
                                    .child(
                                        button(
                                            "settings/auto-update-toggle",
                                            if self.state.auto_update_check {
                                                "On"
                                            } else {
                                                "Off"
                                            },
                                        )
                                        .on_press(|s: &mut RustZone| s.toggle_auto_update_check()),
                                    ),
                            )
                        }
                    })
            }
        };

        let settings_header = if is_mobile {
            col()
                .w_full()
                .px(16.0)
                .py(12.0)
                .gap(10.0)
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            row()
                                .items_center()
                                .gap(8.0)
                                .child(icon("settings", 16.0, rgb(p.accent)))
                                .child(
                                    text("Settings")
                                        .font(font_ui(15.5, 700.0))
                                        .color(rgb(p.foreground)),
                                ),
                        )
                        .child(
                            icon_button("settings/close", "close", "Close (Esc)")
                                .on_press(|s: &mut RustZone| s.settings_modal = false),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(4.0)
                        .child(tab_btn(0, "star", "Appearance"))
                        .child(tab_btn(1, "key", "Account"))
                        .child(tab_btn(2, "layers", "Storage")),
                )
        } else {
            row()
                .w_full()
                .px(20.0)
                .py(13.0)
                .items_center()
                .justify_between()
                .gap(12.0)
                .child(
                    row()
                        .items_center()
                        .gap(8.0)
                        .child(icon("settings", 16.0, rgb(p.accent)))
                        .child(
                            text("Settings")
                                .font(font_ui(15.5, 700.0))
                                .color(rgb(p.foreground)),
                        ),
                )
                .child(
                    row()
                        .items_center()
                        .gap(4.0)
                        .child(tab_btn(0, "star", "Appearance"))
                        .child(tab_btn(1, "key", "Account"))
                        .child(tab_btn(2, "layers", "Storage")),
                )
                .child(
                    icon_button("settings/close", "close", "Close (Esc)")
                        .on_press(|s: &mut RustZone| s.settings_modal = false),
                )
        };

        let card = card.child(settings_header).child(h_divider()).child(
            col()
                .key("scroll/settings")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(scroll_spec())
                .child(body),
        );

        modal_backdrop("modal/settings", |s| s.settings_modal = false, card)
    }

    pub fn cookie_modal(&self, is_mobile: bool) -> El {
        let p = palette();
        let is_dmu = crate::instance::dmu();
        let sign_in_label = if self.auth_in_progress {
            "Cancel sign-in"
        } else if cfg!(target_os = "android") {
            if is_dmu {
                "Sign in with DMU SSO"
            } else {
                "Sign in with SSO"
            }
        } else {
            "Sign in with Browser"
        };
        let browser_btn = if self.auth_in_progress {
            button("cookie/cancel", sign_in_label)
                .on_press(|s: &mut RustZone| s.cancel_browser_login())
        } else {
            button_accent("cookie/browser", sign_in_label)
                .on_press(|s: &mut RustZone| s.start_browser_login_fresh())
        };
        let actions = if is_mobile {
            col()
                .w_full()
                .gap(10.0)
                .child(browser_btn.w_full().justify_center())
                .child(
                    button_icon("cookie/paste", "clipboard", "Paste Cookie from Clipboard")
                        .w_full()
                        .justify_center()
                        .on_press(|s: &mut RustZone| s.paste_cookie_from_clipboard()),
                )
        } else {
            row().gap(10.0).child(browser_btn).child(
                button_icon("cookie/paste", "clipboard", "Paste Cookie from Clipboard")
                    .on_press(|s: &mut RustZone| s.paste_cookie_from_clipboard()),
            )
        };
        let prompt = if is_dmu {
            if cfg!(target_os = "android") {
                "Sign in to DMU LearningZone using the built-in SSO window, or paste a copied Cookie header from your clipboard."
            } else {
                "Sign in to DMU LearningZone with the browser popup, or paste a copied Cookie header from your clipboard."
            }
        } else if cfg!(target_os = "android") {
            "Sign in using the built-in SSO window, or paste a copied Cookie header from your clipboard."
        } else {
            "Sign in with the browser popup, or paste a copied Cookie header from your clipboard."
        };
        let mut content = col()
            .w_full()
            .padding(20.0)
            .gap(14.0)
            .child(
                text(prompt)
                    .font(font_ui(13.0, 400.0))
                    .color(rgb(p.muted))
                    .wrap(),
            )
            .child(actions);

        if let Some(err) = &self.cookie_modal_error {
            content = content.child(
                col()
                    .w_full()
                    .padding(10.0)
                    .radius(r_sm())
                    .fill(tint(p.red, 0x22))
                    .border(1.0, tint(p.red, 0x55))
                    .child(
                        text(err.as_str())
                            .w_full()
                            .font(font_ui(12.5, 500.0))
                            .color(rgb(p.red))
                            .wrap(),
                    ),
            );
        }

        let (rim_top, rim_bot) = crate::ui::rim_colors();
        let card = col()
            .key("modal/cookie-card")
            .w_full()
            .max_w(500.0)
            .radius(r_lg())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border_gradient(1.0, rim_top, rim_bot)
            .box_shadow(modal_shadow())
            .transition(motion::modal_transition())
            .transition_motion(motion::pop(), motion::snappy())
            .child(
                row()
                    .w_full()
                    .px(20.0)
                    .py(14.0)
                    .items_center()
                    .justify_between()
                    .child(
                        text("Sign in to LearningZone")
                            .font(font_ui(15.5, 700.0))
                            .color(rgb(p.foreground)),
                    )
                    .child(
                        icon_button("cookie/close", "close", "Close (Esc)")
                            .on_press(|s: &mut RustZone| s.cookie_modal = false),
                    ),
            )
            .child(h_divider())
            .child(content);

        modal_backdrop("modal/cookie", |s| s.cookie_modal = false, card)
    }

    pub fn note_editor_panel(&self, docked: bool) -> El {
        let p = palette();
        let Some(editor) = &self.note_editor else {
            return el();
        };
        let words = NoteEditor::word_count(&self.note_edit);
        let lines = NoteEditor::line_count(&self.note_edit);
        let dirty = editor.is_dirty(&self.note_edit);
        let links = NoteEditor::extract_links(&self.note_edit.text);
        let has_preview = self.doc_preview.is_some();
        let note_title = editor.title.clone();

        let mut header_actions = row().items_center().gap(4.0).shrink_by(0.0);
        if has_preview {
            header_actions = header_actions
                .child(
                    icon_button(
                        "note/insert-link",
                        "link",
                        "Insert current page, slide, or video timestamp",
                    )
                    .on_press(|s: &mut RustZone| s.insert_preview_link_into_note()),
                )
                .child(
                    icon_button(
                        "note/dock",
                        "columns",
                        if docked {
                            "Switch to modal view"
                        } else {
                            "Dock side-by-side"
                        },
                    )
                    .on_press(|s: &mut RustZone| {
                        if let Some(ed) = &mut s.note_editor {
                            ed.docked = !ed.docked;
                        }
                    }),
                );
        }
        header_actions = header_actions
            .child(
                button_accent("note/save", "Save").on_press(|s: &mut RustZone| {
                    if s.note_editor.as_ref().is_some_and(|e| e.docked) {
                        s.save_note_editor();
                        s.push_toast("Note saved");
                    } else {
                        s.save_and_close_note_editor();
                    }
                }),
            )
            .child(
                icon_button("note/close", "close", "Save & Close (Esc)")
                    .on_press(|s: &mut RustZone| s.save_and_close_note_editor()),
            );

        let mut links_strip = row()
            .w_full()
            .px(16.0)
            .py(8.0)
            .gap(6.0)
            .flex_wrap()
            .fill(tint(p.foreground, 0x05));
        for (ix, link) in links.iter().enumerate() {
            match link {
                crate::note_editor::NoteLink::Page { index, label } => {
                    let target_ix = *index;
                    links_strip = links_strip.child(
                        el().key(format!("note/link/p/{ix}"))
                            .px(8.0)
                            .py(3.0)
                            .radius(r_pill())
                            .fill(tint(p.accent, 0x1e))
                            .border(1.0, tint(p.accent, 0x45))
                            .cursor(Cursor::Pointer)
                            .on_press_tx(move |s: &mut RustZone, tx: &mut rune::Tx| {
                                s.jump_preview_to_page(target_ix, Some(tx));
                            })
                            .child(
                                text(label.as_str())
                                    .font(font_mono(11.0, 600.0))
                                    .color(rgb(p.accent)),
                            ),
                    );
                }
                crate::note_editor::NoteLink::Timestamp { seconds, label } => {
                    let target_sec = *seconds;
                    links_strip = links_strip.child(
                        el().key(format!("note/link/t/{ix}"))
                            .px(8.0)
                            .py(3.0)
                            .radius(r_pill())
                            .fill(tint(p.green, 0x1e))
                            .border(1.0, tint(p.green, 0x45))
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut RustZone| {
                                if let Some(player) = s.media_player() {
                                    player.seek(target_sec);
                                }
                            })
                            .child(
                                text(label.as_str())
                                    .font(font_mono(11.0, 600.0))
                                    .color(rgb(p.green)),
                            ),
                    );
                }
            }
        }

        let (rim_top, rim_bot) = crate::ui::rim_colors();
        let mut card = if docked {
            col()
                .key("panel/note-docked")
                .w(360.0)
                .h_full()
                .shrink_by(0.0)
                .fill(rgb(p.panel))
                .border_sides([0.0, 0.0, 0.0, 1.0], divider_color())
        } else {
            col()
                .key("modal/note-card")
                .w_full()
                .max_w(720.0)
                .h(540.0)
                .radius(r_lg())
                .continuous_corners()
                .clip_rounded(r_lg())
                .fill(rgb(p.panel))
                .border_gradient(1.0, rim_top, rim_bot)
                .box_shadow(modal_shadow())
                .transition(motion::modal_transition())
                .transition_motion(motion::pop(), motion::snappy())
        };

        card = card
            .child(
                row()
                    .w_full()
                    .px(16.0)
                    .py(12.0)
                    .items_center()
                    .justify_between()
                    .gap(8.0)
                    .child(
                        row()
                            .items_center()
                            .gap(8.0)
                            .grow(1.0)
                            .min_w(0.0)
                            .child(icon("file_text", 16.0, rgb(p.accent)))
                            .child(
                                text(editor.title.as_str())
                                    .font(font_ui(14.0, 700.0))
                                    .color(rgb(p.foreground))
                                    .truncate(),
                            )
                            .child(if dirty {
                                pill("Unsaved", p.yellow)
                            } else {
                                pill("Saved", p.green)
                            }),
                    )
                    .child(header_actions),
            )
            .child(h_divider());

        if !links.is_empty() {
            card = card.child(links_strip).child(h_divider());
        }

        card.child(
            col()
                .key("scroll/note-editor")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .padding(16.0)
                .fill(rgb(p.background))
                .scroll(scroll_spec())
                .child(
                    text_input(&self.note_edit, font_mono(13.5, 400.0).lh(21.0))
                        .key("note/input")
                        .label("Topic notes")
                        .w_full()
                        .grow(1.0)
                        .color(rgb(p.foreground))
                        .placeholder(
                            "Write study notes... Use [Page N], [Slide N], [MM:SS] or Q:/A: cards",
                            rgb(p.muted),
                        )
                        .on_edit(|s: &mut RustZone| &mut s.note_edit),
                ),
        )
        .child(h_divider())
        .child(
            row()
                .w_full()
                .px(16.0)
                .py(10.0)
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(
                    row()
                        .items_center()
                        .gap(12.0)
                        .child(
                            row()
                                .items_center()
                                .gap(5.0)
                                .child(icon("type", 12.0, rgb(p.muted)))
                                .child(caption(format!("{words}w"))),
                        )
                        .child(
                            row()
                                .items_center()
                                .gap(5.0)
                                .child(icon("list", 12.0, rgb(p.muted)))
                                .child(caption(format!("{lines}L"))),
                        ),
                )
                .child(
                    row()
                        .items_center()
                        .gap(6.0)
                        .child(button("note/drill", "Drill").on_press(move |s: &mut RustZone| {
                            let cards =
                                crate::flashcards::from_markdown_note(&note_title, &s.note_edit.text);
                            match crate::flashcards::FlashcardDrill::new(note_title.clone(), cards) {
                                Some(drill) => s.flashcard_drill = Some(drill),
                                None => s.push_toast(
                                    "Add Q: / A: lines or ## Headings in this note to drill flashcards",
                                ),
                            }
                        }))
                        .child(kbd(format!("{}S", platform::MOD_PREFIX)))
                        .child(button("note/clear", "Clear").on_press(|s: &mut RustZone| {
                            s.note_edit.clear();
                        })),
                ),
        )
    }

    pub fn note_modal(&self) -> El {
        let Some(editor) = &self.note_editor else {
            return el();
        };
        if editor.docked && self.doc_preview.is_some() {
            return el();
        }
        modal_backdrop(
            "modal/note",
            |s| s.save_and_close_note_editor(),
            self.note_editor_panel(false),
        )
    }

    pub fn flashcard_drill_modal(&self) -> El {
        let p = palette();
        let Some(drill) = &self.flashcard_drill else {
            return el();
        };
        let (rim_top, rim_bot) = crate::ui::rim_colors();
        let seq = drill.card_seq;
        let mastered = drill.mastered;
        let total = drill.total.max(1);
        let progress_frac = (mastered as f32 / total as f32).clamp(0.0, 1.0);
        let card_counter = if drill.is_finished() {
            format!("{total} / {total}")
        } else {
            format!("{} / {total}", (mastered + 1).min(total))
        };

        let progress_bar = row()
            .w_full()
            .h(4.0)
            .fill(tint(p.foreground, 0x0e))
            .child(el().w(0.0).h_full().grow(progress_frac).fill(rgb(p.green)))
            .child(el().w(0.0).h_full().grow((1.0 - progress_frac).max(0.0)));

        let (body, footer) = match drill.current() {
            Some(crate::flashcards::DrillCard::Quiz(q)) => {
                let revealed = drill.flipped;
                let mut content = col().w_full().gap(14.0).child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            text(format!("Question {}", q.number))
                                .font(font_ui(13.0, 700.0))
                                .color(rgb(p.accent)),
                        )
                        .child(if !q.score.is_empty() && revealed {
                            pill(q.score.as_str(), p.muted)
                        } else {
                            el()
                        }),
                );

                if let Some(doc) = &q.prompt_doc {
                    content = content.child(self.render_scoped_doc_blocks(
                        doc,
                        14.0,
                        &format!("drill/q/{seq}"),
                    ));
                } else if !q.prompt.is_empty() {
                    content = content.child(
                        text(q.prompt.as_str())
                            .w_full()
                            .font(font_ui(14.0, 400.0).lh(21.0))
                            .color(rgb(p.foreground))
                            .wrap()
                            .selectable(true),
                    );
                }

                // Interactive multiple-choice / multi-select options matching Quiz UI
                if !q.options.is_empty() {
                    let mut opts_col = col().w_full().gap(7.0);
                    for (o_ix, opt) in q.options.iter().enumerate() {
                        let picked = drill.picked_options.contains(&o_ix);
                        let is_correct =
                            opt.is_expected || (opt.selected && opt.correct_mark == Some(true));
                        let (row_fill, row_border, box_color) = if revealed {
                            if is_correct {
                                (tint(p.green, 0x18), tint(p.green, 0x66), rgb(p.green))
                            } else if picked {
                                (tint(p.red, 0x18), tint(p.red, 0x66), rgb(p.red))
                            } else {
                                (
                                    rgb(p.background),
                                    divider_subtle(),
                                    tint(p.foreground, 0x40),
                                )
                            }
                        } else if picked {
                            (tint(p.accent, 0x18), tint(p.accent, 0x66), rgb(p.accent))
                        } else {
                            (
                                rgb(p.background),
                                divider_subtle(),
                                tint(p.foreground, 0x40),
                            )
                        };

                        let filled = picked || (revealed && is_correct);
                        let indicator = el()
                            .size(18.0, 18.0)
                            .radius(if opt.is_multi { 4.0 } else { 9.0 })
                            .border(1.5, box_color)
                            .fill(if filled {
                                box_color
                            } else {
                                Color::TRANSPARENT
                            })
                            .center()
                            .shrink_by(0.0)
                            .child(if filled {
                                icon(
                                    if revealed && picked && !is_correct {
                                        "close"
                                    } else {
                                        "check"
                                    },
                                    11.0,
                                    contrast_text(if revealed {
                                        if is_correct { p.green } else { p.red }
                                    } else {
                                        p.accent
                                    }),
                                )
                            } else {
                                el()
                            });

                        let is_multi = opt.is_multi;
                        let mut opt_row = row()
                            .key(format!("drill/opt/{seq}/{o_ix}"))
                            .w_full()
                            .px(12.0)
                            .py(10.0)
                            .items_start()
                            .gap(10.0)
                            .radius(r_sm())
                            .continuous_corners()
                            .fill(row_fill)
                            .border(1.0, row_border)
                            .cursor(if revealed {
                                Cursor::Default
                            } else {
                                Cursor::Pointer
                            })
                            .on_press(move |s: &mut RustZone| {
                                if let Some(d) = &mut s.flashcard_drill {
                                    d.toggle_option(o_ix, is_multi);
                                }
                            })
                            .child(indicator)
                            .child(if let Some(doc) = &opt.label_doc {
                                col()
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .child(self.render_scoped_doc_blocks(
                                        doc,
                                        13.5,
                                        &format!("drill/optdoc/{seq}/{o_ix}"),
                                    ))
                            } else {
                                text(opt.label.as_str())
                                    .font(font_ui(
                                        13.5,
                                        if picked || (revealed && is_correct) {
                                            600.0
                                        } else {
                                            400.0
                                        },
                                    ))
                                    .color(rgb(p.foreground))
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .wrap()
                            });

                        if revealed && is_correct {
                            opt_row = opt_row.child(pill("Correct answer", p.green));
                        }
                        opts_col = opts_col.child(opt_row);
                    }
                    content = content.child(opts_col);
                }

                // Matching pairs
                if !q.matches.is_empty() {
                    let mut mcol = col().w_full().gap(6.0);
                    for (m_ix, m) in q.matches.iter().enumerate() {
                        let right = if revealed {
                            format!("{} {}", m.choice_num, m.choice_label)
                        } else {
                            "?".into()
                        };
                        mcol = mcol.child(
                            row()
                                .key(format!("drill/match/{seq}/{m_ix}"))
                                .w_full()
                                .px(12.0)
                                .py(8.0)
                                .items_center()
                                .justify_between()
                                .gap(12.0)
                                .radius(r_sm())
                                .fill(rgb(p.background))
                                .border(1.0, divider_subtle())
                                .child(
                                    text(m.prompt.as_str())
                                        .font(font_ui(13.0, 500.0))
                                        .color(rgb(p.foreground))
                                        .grow(1.0)
                                        .min_w(0.0)
                                        .wrap(),
                                )
                                .child(
                                    text(right)
                                        .font(font_ui(13.0, 600.0))
                                        .color(rgb(if revealed { p.green } else { p.muted })),
                                ),
                        );
                    }
                    content = content.child(mcol);
                }

                // Interactive ordering items matching quiz-taking UX (drag-and-drop + rank picker)
                if !q.order_items.is_empty() {
                    #[derive(Clone, Copy)]
                    struct DrillOrderDrag {
                        pos: usize,
                    }
                    let count = q.order_items.len();
                    let perm: Vec<usize> = if drill.order_perm.len() == count {
                        drill.order_perm.clone()
                    } else {
                        (0..count).collect()
                    };
                    let mut ord_col = col().w_full().gap(6.0);
                    for (pos, &orig_ix) in perm.iter().enumerate() {
                        let item = &q.order_items[orig_ix];
                        let number = pos + 1;
                        let expected_num = item
                            .expected_rank
                            .as_deref()
                            .and_then(|s| s.parse::<usize>().ok());
                        let is_right = revealed && expected_num == Some(number);
                        let target = drill.order_target.filter(|&(t_pos, _)| t_pos == pos);
                        let open = !revealed && drill.order_picker == Some(pos);

                        if !revealed {
                            let color = if open { p.accent } else { p.muted };
                            let picker = row()
                                .key(format!("drill/rank/{seq}/{pos}"))
                                .role("button")
                                .label(format!("Position {number}"))
                                .cursor(Cursor::Pointer)
                                .w(52.0)
                                .h(34.0)
                                .shrink_by(0.0)
                                .px(10.0)
                                .items_center()
                                .justify_between()
                                .radius(r_sm())
                                .fill(if open {
                                    tint(p.accent, 0x16)
                                } else {
                                    rgb(p.background)
                                })
                                .border(1.0, tint(color, 0x88))
                                .hover_fill(rgb(p.raised))
                                .child(
                                    text(number.to_string())
                                        .font(font_ui(13.0, 600.0))
                                        .color(rgb(color)),
                                )
                                .child(icon("chevron", 13.0, rgb(color)).icon_rotation(
                                    if open { -1.0 } else { 1.0 } * std::f32::consts::FRAC_PI_2,
                                ))
                                .on_press(move |s: &mut RustZone| {
                                    if let Some(d) = &mut s.flashcard_drill {
                                        d.order_picker = (!open).then_some(pos);
                                    }
                                });

                            let mut grip = col().gap(3.0).shrink_by(0.0);
                            for _ in 0..3 {
                                grip = grip.child(
                                    row()
                                        .gap(3.0)
                                        .child(el().size(3.0, 3.0).radius(1.5).fill(rgb(p.muted)))
                                        .child(el().size(3.0, 3.0).radius(1.5).fill(rgb(p.muted))),
                                );
                            }

                            let drag = row()
                                .key(format!("drill/drag/{seq}/{orig_ix}"))
                                .grow(1.0)
                                .min_w(0.0)
                                .items_center()
                                .gap(12.0)
                                .py(8.0)
                                .cursor(Cursor::Grab)
                                .drag_payload(DrillOrderDrag { pos })
                                .drag_preview_label(item.label.chars().take(60).collect::<String>())
                                .on_payload_drag_start(|s: &mut RustZone, _, _| {
                                    if let Some(d) = &mut s.flashcard_drill {
                                        d.order_picker = None;
                                    }
                                })
                                .on_payload_drag_end(|s: &mut RustZone, _, _| {
                                    if let Some(d) = &mut s.flashcard_drill {
                                        d.order_target = None;
                                    }
                                })
                                .child(grip)
                                .child(
                                    text(item.label.as_str())
                                        .font(font_ui(14.0, 500.0))
                                        .color(rgb(p.foreground))
                                        .grow(1.0)
                                        .min_w(0.0)
                                        .wrap(),
                                );

                            let below = target.is_some_and(|(_, b)| b);
                            let row_el = row()
                                .key(format!("drill/ord/{seq}/{pos}/{orig_ix}"))
                                .w_full()
                                .px(10.0)
                                .py(5.0)
                                .gap(12.0)
                                .items_center()
                                .radius(r_sm())
                                .fill(if target.is_some() || open {
                                    tint(p.accent, 0x16)
                                } else {
                                    rgb(p.background)
                                })
                                .hover_fill(rgb(p.raised))
                                .border_sides(
                                    if target.is_none() {
                                        [1.0; 4]
                                    } else if below {
                                        [0.0, 0.0, 3.0, 0.0]
                                    } else {
                                        [3.0, 0.0, 0.0, 0.0]
                                    },
                                    if target.is_some() {
                                        rgb(p.accent)
                                    } else {
                                        divider_subtle()
                                    },
                                )
                                .motion(motion::snappy())
                                .on_payload_hover(move |s: &mut RustZone, hover, _| {
                                    let Some(d) = &mut s.flashcard_drill else {
                                        return;
                                    };
                                    if hover.left() {
                                        if d.order_target.is_some_and(|(t, _)| t == pos) {
                                            d.order_target = None;
                                        }
                                    } else if let Some(src) = hover.downcast_ref::<DrillOrderDrag>()
                                        && src.pos != pos
                                    {
                                        d.order_target = Some((pos, src.pos < pos));
                                    }
                                })
                                .on_payload_drop_as::<RustZone, DrillOrderDrag>(
                                    move |s, src, _, _| {
                                        if let Some(d) = &mut s.flashcard_drill {
                                            d.reorder_item(src.pos, pos);
                                        }
                                    },
                                )
                                .child(picker)
                                .child(drag);
                            ord_col = ord_col.child(row_el);
                        } else {
                            let (row_fill, row_border, badge_color) = if is_right {
                                (tint(p.green, 0x14), tint(p.green, 0x55), p.green)
                            } else {
                                (tint(p.red, 0x14), tint(p.red, 0x55), p.red)
                            };
                            let mut r = row()
                                .key(format!("drill/ord-rev/{seq}/{pos}/{orig_ix}"))
                                .w_full()
                                .px(12.0)
                                .py(9.0)
                                .items_center()
                                .gap(10.0)
                                .radius(r_sm())
                                .fill(row_fill)
                                .border(1.0, row_border)
                                .child(pill(number.to_string(), badge_color))
                                .child(
                                    text(item.label.as_str())
                                        .font(font_ui(14.0, 500.0).lh(19.0))
                                        .color(rgb(p.foreground))
                                        .grow(1.0)
                                        .min_w(0.0)
                                        .wrap(),
                                );
                            if !is_right && let Some(exp) = &item.expected_rank {
                                r = r.child(pill(format!("Position {exp}"), p.blue));
                            } else if is_right {
                                r = r.child(icon("check", 14.0, rgb(p.green)).shrink_by(0.));
                            }
                            ord_col = ord_col.child(r);
                        }
                    }
                    content = content.child(ord_col);
                }

                // Interactive Fill-in-the-Blanks inputs before reveal
                if !q.blanks.is_empty() && !revealed {
                    let mut inputs_col = col().w_full().gap(8.0);
                    for (bi, edit) in drill.blank_edits.iter().enumerate() {
                        let label = if q.blanks.len() == 1 {
                            "Answer".to_owned()
                        } else {
                            format!("Blank {}", bi + 1)
                        };
                        inputs_col = inputs_col.child(
                            row()
                                .key(format!("drill/blk-in/{seq}/{bi}"))
                                .w_full()
                                .items_center()
                                .gap(10.0)
                                .child(
                                    text(label)
                                        .w(68.0)
                                        .font(font_ui(12.5, 600.0))
                                        .color(rgb(p.muted)),
                                )
                                .child(
                                    el().grow(1.0)
                                        .min_w(0.0)
                                        .px(10.0)
                                        .py(7.0)
                                        .radius(r_sm())
                                        .fill(rgb(p.background))
                                        .border(1.0, divider_color())
                                        .child(
                                            text_input(edit, font_ui(13.5, 400.0))
                                                .key(format!("drill/blk-edit/{seq}/{bi}"))
                                                .label("Blank answer")
                                                .single_line()
                                                .w_full()
                                                .color(rgb(p.foreground))
                                                .placeholder("Type your answer…", rgb(p.muted))
                                                .on_edit(move |s: &mut RustZone| {
                                                    &mut s
                                                        .flashcard_drill
                                                        .as_mut()
                                                        .unwrap()
                                                        .blank_edits[bi]
                                                }),
                                        ),
                                ),
                        );
                    }
                    content = content.child(inputs_col);
                }

                // Revealed answers & feedback
                if revealed {
                    let has_answer_key = q
                        .options
                        .iter()
                        .any(|o| o.is_expected || (o.selected && o.correct_mark == Some(true)))
                        || !q.matches.is_empty()
                        || !q.order_items.is_empty()
                        || q.blanks.iter().any(|b| b.expected.is_some())
                        || !q.answers.is_empty();
                    if !has_answer_key {
                        content = content.child(
                            row()
                                .w_full()
                                .padding(12.0)
                                .items_center()
                                .gap(8.0)
                                .radius(r_sm())
                                .fill(rgb(p.background))
                                .border(1.0, divider_subtle())
                                .child(icon("help", 14.0, rgb(p.muted)))
                                .child(
                                    caption(
                                        "Brightspace did not release the answer key for this question.",
                                    )
                                    .wrap(),
                                ),
                        );
                    }
                    if !q.blanks.is_empty() {
                        let mut blk_box = col().w_full().gap(6.0);
                        for (bi, blank) in q.blanks.iter().enumerate() {
                            if let Some(exp) = &blank.expected {
                                let label = if q.blanks.len() == 1 {
                                    "Correct answer".to_owned()
                                } else {
                                    format!("Blank {}", bi + 1)
                                };
                                blk_box = blk_box.child(
                                    row()
                                        .key(format!("drill/blk/{seq}/{bi}"))
                                        .w_full()
                                        .px(12.0)
                                        .py(9.0)
                                        .items_center()
                                        .justify_between()
                                        .gap(10.0)
                                        .radius(r_sm())
                                        .fill(tint(p.green, 0x12))
                                        .border(1.0, tint(p.green, 0x38))
                                        .child(
                                            text(label)
                                                .font(font_ui(12.0, 700.0))
                                                .color(rgb(p.green)),
                                        )
                                        .child(
                                            text(exp.as_str())
                                                .font(font_ui(13.5, 600.0))
                                                .color(rgb(p.foreground))
                                                .wrap(),
                                        ),
                                );
                            }
                        }
                        content = content.child(blk_box);
                    }
                    if q.blanks.is_empty() && !q.answers.is_empty() {
                        let mut ans_box = col()
                            .w_full()
                            .padding(12.0)
                            .gap(6.0)
                            .radius(r_sm())
                            .fill(tint(p.green, 0x12))
                            .border(1.0, tint(p.green, 0x38))
                            .child(
                                text("Recorded response")
                                    .font(font_ui(11.5, 700.0))
                                    .color(rgb(p.green)),
                            );
                        for ans in &q.answers {
                            ans_box = ans_box.child(
                                text(ans.as_str())
                                    .font(font_ui(13.5, 400.0).lh(20.0))
                                    .color(rgb(p.foreground))
                                    .wrap(),
                            );
                        }
                        content = content.child(ans_box);
                    }
                    if let Some(fb) = q.feedback.as_deref().filter(|s| !s.trim().is_empty()) {
                        content = content.child(
                            col()
                                .w_full()
                                .padding(12.0)
                                .gap(4.0)
                                .radius(r_sm())
                                .fill(tint(p.accent, 0x10))
                                .border(1.0, tint(p.accent, 0x32))
                                .child(
                                    text("Feedback")
                                        .font(font_ui(11.5, 700.0))
                                        .color(rgb(p.accent)),
                                )
                                .child(
                                    text(fb)
                                        .font(font_ui(13.0, 400.0).lh(20.0))
                                        .color(rgb(p.foreground))
                                        .wrap(),
                                ),
                        );
                    }
                }

                let interactive =
                    !q.options.is_empty() || !q.order_items.is_empty() || !q.blanks.is_empty();
                let action_bar = if revealed {
                    row()
                        .key(format!("drill/actions/rev/{seq}"))
                        .w_full()
                        .items_center()
                        .justify_end()
                        .gap(8.0)
                        .child(
                            button(format!("drill/again/{seq}"), "Review again").on_press(
                                |s: &mut RustZone| {
                                    if let Some(d) = &mut s.flashcard_drill {
                                        d.mark_review_again();
                                    }
                                },
                            ),
                        )
                        .child(
                            button_accent(format!("drill/got/{seq}"), "Got it").on_press(
                                |s: &mut RustZone| {
                                    if let Some(d) = &mut s.flashcard_drill {
                                        d.mark_got_it();
                                    }
                                },
                            ),
                        )
                } else {
                    row()
                        .key(format!("drill/actions/ask/{seq}"))
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(8.0)
                        .child(button(format!("drill/skip/{seq}"), "Skip").on_press(
                            |s: &mut RustZone| {
                                if let Some(d) = &mut s.flashcard_drill {
                                    d.mark_review_again();
                                }
                            },
                        ))
                        .child(
                            button_accent(
                                format!("drill/check/{seq}"),
                                if interactive {
                                    "Check answer"
                                } else {
                                    "Show answer"
                                },
                            )
                            .on_press(|s: &mut RustZone| {
                                if let Some(d) = &mut s.flashcard_drill {
                                    d.flip();
                                }
                            }),
                        )
                };

                (
                    col()
                        .key(format!("scroll/drill-body/{seq}"))
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .padding(20.0)
                        .scroll(scroll_spec())
                        .child(content),
                    Some(action_bar),
                )
            }
            Some(crate::flashcards::DrillCard::Note(card)) => {
                let revealed = drill.flipped;
                let mut content = col().w_full().gap(14.0).child(
                    col()
                        .w_full()
                        .padding(16.0)
                        .gap(6.0)
                        .radius(r_md())
                        .fill(rgb(p.background))
                        .border(1.0, divider_subtle())
                        .child(
                            text("Question")
                                .font(font_ui(11.5, 700.0))
                                .color(rgb(p.accent)),
                        )
                        .child(
                            text(card.front.as_str())
                                .font(font_ui(15.0, 550.0).lh(22.0))
                                .color(rgb(p.foreground))
                                .wrap(),
                        ),
                );
                if revealed {
                    content = content.child(
                        col()
                            .w_full()
                            .padding(16.0)
                            .gap(6.0)
                            .radius(r_md())
                            .fill(tint(p.green, 0x10))
                            .border(1.0, tint(p.green, 0x38))
                            .child(
                                text("Answer")
                                    .font(font_ui(11.5, 700.0))
                                    .color(rgb(p.green)),
                            )
                            .child(
                                text(card.back.as_str())
                                    .font(font_ui(14.0, 400.0).lh(22.0))
                                    .color(rgb(p.foreground))
                                    .wrap(),
                            ),
                    );
                }
                let action_bar = if revealed {
                    row()
                        .key(format!("drill/note-rev/{seq}"))
                        .w_full()
                        .justify_end()
                        .gap(8.0)
                        .child(
                            button(format!("drill/again/{seq}"), "Review again").on_press(
                                |s: &mut RustZone| {
                                    if let Some(d) = &mut s.flashcard_drill {
                                        d.mark_review_again();
                                    }
                                },
                            ),
                        )
                        .child(
                            button_accent(format!("drill/got/{seq}"), "Got it").on_press(
                                |s: &mut RustZone| {
                                    if let Some(d) = &mut s.flashcard_drill {
                                        d.mark_got_it();
                                    }
                                },
                            ),
                        )
                } else {
                    row()
                        .key(format!("drill/note-ask/{seq}"))
                        .w_full()
                        .justify_end()
                        .child(
                            button_accent(format!("drill/check/{seq}"), "Show answer").on_press(
                                |s: &mut RustZone| {
                                    if let Some(d) = &mut s.flashcard_drill {
                                        d.flip();
                                    }
                                },
                            ),
                        )
                };
                (
                    col()
                        .key(format!("scroll/drill-note/{seq}"))
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .padding(20.0)
                        .scroll(scroll_spec())
                        .child(content),
                    Some(action_bar),
                )
            }
            None => (
                col()
                    .w_full()
                    .grow(1.0)
                    .padding(36.0)
                    .gap(14.0)
                    .center()
                    .child(icon("check", 32.0, rgb(p.green)))
                    .child(
                        text("Deck complete!")
                            .font(font_ui(18.0, 700.0))
                            .color(rgb(p.foreground)),
                    )
                    .child(caption(format!("You reviewed all {} cards.", drill.total)))
                    .child(
                        button_accent("drill/done", "Close")
                            .on_press(|s: &mut RustZone| s.flashcard_drill = None),
                    ),
                None,
            ),
        };

        let mut card = col()
            .key("modal/drill-card")
            .w_full()
            .max_w(820.0)
            .h(640.0)
            .radius(r_lg())
            .continuous_corners()
            .clip_rounded(r_lg())
            .fill(rgb(p.panel))
            .border_gradient(1.0, rim_top, rim_bot)
            .box_shadow(modal_shadow())
            .child(
                row()
                    .w_full()
                    .px(20.0)
                    .py(14.0)
                    .items_center()
                    .justify_between()
                    .gap(12.0)
                    .child(
                        text(drill.title.as_str())
                            .font(font_ui(15.0, 700.0))
                            .color(rgb(p.foreground))
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(
                        row()
                            .items_center()
                            .gap(8.0)
                            .shrink_by(0.0)
                            .child(pill(card_counter, p.muted))
                            .child(
                                icon_button("drill/close", "close", "Close (Esc)")
                                    .on_press(|s: &mut RustZone| s.flashcard_drill = None),
                            ),
                    ),
            )
            .child(progress_bar)
            .child(body);

        if let Some(footer_bar) = footer {
            card = card
                .child(h_divider())
                .child(el().w_full().px(20.0).py(12.0).child(footer_bar));
        }

        let mut overlay = modal_backdrop("modal/drill", |s| s.flashcard_drill = None, card);
        if !drill.flipped
            && let Some(pos) = drill.order_picker
            && let Some(crate::flashcards::DrillCard::Quiz(q)) = drill.current()
            && pos < q.order_items.len()
        {
            let count = q.order_items.len();
            let mut choices = col()
                .key("drill/positions")
                .w_full()
                .min_h(0.0)
                .max_h(252.0)
                .scroll(scroll_spec());
            for dest in 0..count {
                let n = dest + 1;
                let selected = dest == pos;
                let mut option = row()
                    .key(format!("drill/move/{seq}/{pos}/{n}"))
                    .role("menuitem")
                    .label(format!("Move to position {n}"))
                    .focusable(true)
                    .cursor(Cursor::Pointer)
                    .w_full()
                    .h(34.0)
                    .shrink_by(0.0)
                    .px(10.0)
                    .items_center()
                    .justify_between()
                    .radius(r_sm())
                    .fill(if selected {
                        tint(p.accent, 0x22)
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover_fill(tint(p.accent, 0x32))
                    .child(
                        text(n.to_string())
                            .font(font_ui(13.0, 600.0))
                            .color(rgb(if selected { p.accent } else { p.foreground })),
                    )
                    .on_press(move |s: &mut RustZone| {
                        if let Some(d) = &mut s.flashcard_drill {
                            d.reorder_item(pos, dest);
                        }
                    });
                if selected {
                    option = option.child(icon("check", 14.0, rgb(p.accent)));
                }
                choices = choices.child(option);
            }
            overlay = overlay.child(super::lecturer::anchored_popover(
                &format!("drill/rank/{seq}/{pos}"),
                "drill/rank-menu",
                "Move to position",
                rune::Side::Bottom,
                rune::Align::Start,
                86.0,
                choices,
                |s| {
                    if let Some(d) = &mut s.flashcard_drill {
                        d.order_picker = None;
                    }
                },
            ));
        }
        overlay
    }

    pub fn image_lightbox(&self) -> Option<El> {
        let p = palette();
        let (path, alt) = self.lightbox_image.as_ref()?;
        let img = self.cached_image(path).filter(|i| i.size().is_some())?;
        let (rim_top, rim_bot) = crate::ui::rim_colors();
        let card = col()
            .key("modal/lightbox-card")
            .max_w(960.0)
            .max_h(680.0)
            .padding(16.0)
            .gap(10.0)
            .radius(r_lg())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border_gradient(1.0, rim_top, rim_bot)
            .box_shadow(modal_shadow())
            .transition(motion::modal_transition())
            .transition_motion(motion::pop(), motion::snappy())
            .child(
                el().size(880.0, 580.0)
                    .radius(r_md())
                    .clip_rounded(r_md())
                    .pixels_fit(img.pixels(), SurfaceFit::Fit),
            )
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .child(caption(alt.clone()))
                    .child(
                        button("lightbox/close", "Close")
                            .on_press(|s: &mut RustZone| s.lightbox_image = None),
                    ),
            );
        Some(modal_backdrop(
            "modal/lightbox",
            |s| s.lightbox_image = None,
            card,
        ))
    }

    pub fn help_modal(&self) -> El {
        let p = palette();
        let m = platform::MOD_PREFIX;
        let shortcuts = [
            (format!("{m}K"), "Open command palette (> @ # !)"),
            (format!("{m}\\"), "Toggle course modules sidebar"),
            ("/".into(), "Focus search filter"),
            ("1 – 4".into(), "Switch top-level view or course tab"),
            ("j / k / ↑ / ↓".into(), "Navigate items or scroll view"),
            ("g / G".into(), "Jump to top / bottom"),
            ("R".into(), "Refresh current data"),
            ("y".into(), "Yank selected file to clipboard"),
            (format!("{m},"), "Open Settings"),
            (
                format!("{m}+ / {m}- / {m}0"),
                "Zoom PDF or adjust UI font size",
            ),
            ("Middle-click".into(), "Open topic or course in browser"),
            (
                "Right-click / press and hold".into(),
                "Context actions for files and courses",
            ),
            (format!("{m}S"), "Save topic note"),
            ("1 – 9 / f".into(), "Select quiz option / flag question"),
            (
                "Esc / Backspace".into(),
                "Close a viewer or go back one step",
            ),
            ("?".into(), "Toggle this shortcuts panel"),
        ];

        let mut rows = col().w_full().padding(20.0).gap(9.0);
        for (keys, desc) in shortcuts {
            rows = rows.child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        text(desc)
                            .font(font_ui(13.0, 400.0))
                            .color(rgb(p.foreground)),
                    )
                    .child(kbd(keys)),
            );
        }

        let (rim_top, rim_bot) = crate::ui::rim_colors();
        let card = col()
            .key("modal/help-card")
            .w_full()
            .max_w(480.0)
            .radius(r_lg())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border_gradient(1.0, rim_top, rim_bot)
            .box_shadow(modal_shadow())
            .transition(motion::modal_transition())
            .transition_motion(motion::pop(), motion::snappy())
            .child(
                row()
                    .w_full()
                    .px(20.0)
                    .py(14.0)
                    .items_center()
                    .justify_between()
                    .child(
                        text("Keyboard Shortcuts")
                            .font(font_ui(15.5, 700.0))
                            .color(rgb(p.foreground)),
                    )
                    .child(
                        icon_button("help/close", "close", "Close (Esc)")
                            .on_press(|s: &mut RustZone| s.help_open = false),
                    ),
            )
            .child(h_divider())
            .child(rows);

        let _ = r_pill;
        modal_backdrop("modal/help", |s| s.help_open = false, card)
    }
}

#[test]
fn system_default_with_a_long_installed_font_list() {
    let mut rt = crate::assignment_submission_tests::runtime();
    rt.set_viewport((1280., 1400.), 1.);
    rt.update(|s, tx| {
        s.assignment = None;
        s.settings_modal = true;
        s.state.ui_font_override = Some("monospace".into());
        s.available_fonts = (0..80).map(|i| format!("Example Font {i}")).collect();
        tx.instant();
    });
    rt.frame(0.);
    rt.click("settings/font-dropdown-trigger");
    rt.frame(0.4);
    rt.frame(0.8);
    assert!(rt.presented("font-opt/sys/0").is_some());
    rt.click("font-opt/builtin/0");
    rt.frame(1.);
    assert!(rt.state.state.ui_font_override.is_none());
    assert!(!rt.state.font_dropdown_open);
    assert!(rt.state.settings_modal);
}

#[test]
fn font_picker_search_and_cancel_fit_phone_and_desktop() {
    for (w, h) in [(320., 540.), (390., 840.), (1280., 900.)] {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((w, h), 1.);
        rt.update(|s, tx| {
            s.assignment = None;
            s.settings_modal = true;
            s.state.ui_font_override = Some("Example Font 99".into());
            s.available_fonts = (0..120).map(|i| format!("Example Font {i}")).collect();
            tx.instant();
        });
        rt.frame(0.);
        rt.click("settings/font-dropdown-trigger");
        rt.frame(0.4);
        rt.frame(0.8);
        assert_eq!(rt.state.font_choices().len(), 123);
        for key in [
            "font/back",
            "settings/font-search",
            "font-opt/sys/99",
            "scroll/font-list",
        ] {
            let (r, _) = rt
                .presented(key)
                .unwrap_or_else(|| panic!("{w} missing {key}"));
            assert!(
                r[0] >= 0. && r[0] + r[2] <= w + 1. && r[1] + r[3] <= h + 1. && r[2] > 0.,
                "{w} {key} {r:?}"
            );
        }
        rt.update(|s, tx| {
            assert!(s.on_key(
                &rune::KeyEvent {
                    key: rune::Key::Down,
                    mods: Default::default()
                },
                tx
            ));
            assert_eq!(s.font_cursor, Some(0));
            s.font_override_edit.text = "EXAMPLE FONT 112".into();
        });
        rt.frame(1.);
        assert!(rt.presented("font-opt/sys/112").is_some());
        rt.update(|s, _| s.font_override_edit.text = "no matches".into());
        rt.frame(1.2);
        assert!(rt.presented("font/empty").is_some());
        rt.click("font/clear");
        rt.frame(1.4);
        assert_eq!(rt.state.font_choices().len(), 123);
        if w < 720. {
            rt.click("font/back");
        } else {
            rt.update(|s, tx| {
                assert!(s.on_key(
                    &rune::KeyEvent {
                        key: rune::Key::Escape,
                        mods: Default::default()
                    },
                    tx
                ));
            });
        }
        rt.frame(1.8);
        assert!(rt.state.settings_modal && !rt.state.font_dropdown_open);
        assert_eq!(
            rt.state.state.ui_font_override.as_deref(),
            Some("Example Font 99")
        );
    }
}

#[cfg(test)]
mod fuzzy_palette_tests {
    use super::fuzzy_match;

    #[test]
    fn fuzzy_match_scores_prefix_above_subsequence() {
        let (prefix_score, prefix_ranges) =
            fuzzy_match("Deadlines", "dead").expect("prefix matches");
        let (subseq_score, _) =
            fuzzy_match("Download extra audio data", "dead").expect("subsequence matches");
        assert!(prefix_score > subseq_score);
        assert_eq!(prefix_ranges, vec![(0, 4)]);
    }

    #[test]
    fn fuzzy_match_supports_multi_token_queries_and_highlights() {
        let (_, ranges) =
            fuzzy_match("CTEC2710C — Assessment 2", "ctec ass2").expect("multi-token matches");
        assert!(!ranges.is_empty());
        assert_eq!(ranges[0], (0, 4));
    }

    #[test]
    fn fuzzy_match_rejects_missing_tokens() {
        assert!(fuzzy_match("Settings", "xyz").is_none());
    }

    #[test]
    fn palette_navigation_with_search_focused() {
        use rune::Key;
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((1200.0, 800.0), 1.0);
        rt.update(|s, tx| {
            s.assignment = None;
            s.palette_open = true;
            s.palette_edit.text = ">".into();
            tx.instant();
        });
        rt.frame(0.0);
        rt.update(|_, tx| tx.focus("palette/input", false));
        rt.frame(0.1);
        let last = rt.state.palette_results().len() - 1;
        for (i, (key, expected)) in [
            (Key::Down, 1),
            (Key::Up, 0),
            (Key::Up, last),
            (Key::Down, 0),
            (Key::PageDown, 6),
            (Key::PageUp, 0),
        ]
        .into_iter()
        .enumerate()
        {
            rt.key(rune::KeyEvent {
                key,
                mods: Default::default(),
            });
            rt.frame(0.2 + i as f64 * 0.1);
            assert_eq!(rt.state.palette_selected, expected, "step {i}");
            assert_eq!(rt.state.palette_query(), ">");
        }
    }

    #[test]
    fn palette_enter_executes_selected_item_while_input_focused() {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((1200.0, 800.0), 1.0);
        rt.update(|s, tx| {
            s.assignment = None;
            s.palette_open = true;
            s.palette_edit.text = "> Settings".into();
            tx.instant();
        });
        rt.frame(0.0);
        let (row_rect, _) = rt
            .presented("pal/item/0")
            .expect("palette result row must be visible and non-zero height");
        assert!(row_rect[3] > 20.0, "palette row collapsed: {row_rect:?}");
        rt.update(|_, tx| tx.focus("palette/input", false));
        rt.frame(0.1);
        rt.key(rune::KeyEvent {
            key: rune::Key::Enter,
            mods: Default::default(),
        });
        rt.frame(0.2);
        assert!(!rt.state.palette_open, "Enter should close command palette");
        assert!(
            rt.state.settings_modal,
            "Enter should execute selected Settings action"
        );
    }

    #[test]
    fn disambiguate_palette_items_only_qualifies_colliding_titles() {
        let mut items = vec![
            crate::PaletteItem {
                title: "Lecture Slides.pdf".into(),
                subtitle: "Algorithms / Week 1".into(),
                badge: "PDF".into(),
                action: crate::PaletteAction::Topic(1, 10),
                title_matches: Vec::new(),
                shortcut: None,
            },
            crate::PaletteItem {
                title: "Lecture Slides.pdf".into(),
                subtitle: "Algorithms / Week 2".into(),
                badge: "PDF".into(),
                action: crate::PaletteAction::Topic(1, 11),
                title_matches: Vec::new(),
                shortcut: None,
            },
            crate::PaletteItem {
                title: "Coursework Brief.pdf".into(),
                subtitle: "Algorithms / Assessments".into(),
                badge: "PDF".into(),
                action: crate::PaletteAction::Topic(1, 12),
                title_matches: Vec::new(),
                shortcut: None,
            },
        ];
        super::disambiguate_palette_items(&mut items);
        assert_eq!(items[0].title, "Lecture Slides.pdf (Week 1)");
        assert_eq!(items[1].title, "Lecture Slides.pdf (Week 2)");
        assert_eq!(items[2].title, "Coursework Brief.pdf");
    }

    #[test]
    fn stacked_theme_palette_previews_and_pops_on_escape() {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((1200.0, 800.0), 1.0);
        rt.update(|s, tx| {
            s.assignment = None;
            s.palette_open = true;
            s.push_palette_scope(crate::PaletteScope::Themes);
            tx.instant();
        });
        rt.frame(0.0);
        assert_eq!(rt.state.palette_stack, vec![crate::PaletteScope::Themes]);
        assert!(rt.state.palette_theme_restore.is_some());
        let results = rt.state.palette_results();
        assert!(
            results.len() >= 2,
            "theme sub-lister should list System + built-in themes"
        );
        // First Escape pops the Themes scope rather than closing the whole palette.
        rt.key(rune::KeyEvent {
            key: rune::Key::Escape,
            mods: Default::default(),
        });
        rt.frame(0.1);
        assert!(rt.state.palette_open, "first Esc should pop scope only");
        assert!(rt.state.palette_stack.is_empty());
        assert!(rt.state.palette_theme_restore.is_none());
        // Second Escape closes the palette.
        rt.key(rune::KeyEvent {
            key: rune::Key::Escape,
            mods: Default::default(),
        });
        rt.frame(0.2);
        assert!(!rt.state.palette_open);
    }

    #[test]
    fn ctrl_tab_mru_quick_flip_commits_on_ctrl_release() {
        let mut rt = crate::assignment_submission_tests::runtime();
        // This bare runtime has no App-level key capture.
        rt.on_key = Some(|s, ev, tx| s.on_key_preview(ev, tx) || s.on_key(ev, tx));
        rt.set_modifier_keys(true);
        rt.set_viewport((1200.0, 800.0), 1.0);
        rt.update(|s, _| {
            s.assignment = None;
            s.set_view(crate::View::Deadlines);
            s.set_view(crate::View::Grades);
        });
        rt.frame(0.0);
        assert_eq!(rt.state.view, crate::View::Grades);
        assert!(rt.state.mru_entries.len() >= 2);
        // Press Ctrl+Tab to open MRU switcher targeting previous view (Deadlines).
        let ctrl_mods = rune::Mods {
            ctrl: true,
            ..Default::default()
        };
        rt.key(rune::KeyEvent {
            key: rune::Key::Tab,
            mods: ctrl_mods,
        });
        rt.frame(0.1);
        assert!(rt.state.mru_switcher_open);
        assert_eq!(rt.state.mru_switcher_selected, 1);
        assert!(
            rt.presented("modal/mru-card").is_some(),
            "MRU switcher card should render while Ctrl is held"
        );
        // Releasing Ctrl commits the selected entry immediately.
        rt.key(rune::KeyEvent {
            key: rune::Key::Modifier {
                modifier: rune::Modifier::ControlLeft,
                pressed: false,
            },
            mods: Default::default(),
        });
        rt.frame(0.2);
        assert!(!rt.state.mru_switcher_open);
        assert_eq!(rt.state.view, crate::View::Deadlines);
    }

    #[test]
    fn hover_peek_renders_cleanly() {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((1200.0, 800.0), 1.0);
        rt.update(|s, _| {
            s.assignment = None;
            if let Ok(mut hp) = s.hover_peek.lock() {
                hp.visible = Some(crate::HoverPeekTarget::Topic {
                    course_id: 1,
                    topic_id: 2,
                    title: "Week 4 Slides.pdf".into(),
                    subtitle: "Algorithms / Week 4".into(),
                    kind: "PDF".into(),
                    cached: true,
                    has_note: true,
                });
            }
        });
        rt.frame(0.0);
        assert!(
            rt.presented("app/hover-peek-card").is_some(),
            "hover peek card should render when visible"
        );
    }
}
