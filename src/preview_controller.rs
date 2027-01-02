use super::*;

impl RustZone {
    pub fn open_doc_preview(&mut self, topic: Arc<Topic>) {
        self.begin_preview(topic, None, None);
    }

    pub(crate) fn open_doc_preview_in_course(&mut self, course_id: Option<u64>, topic: Arc<Topic>) {
        self.begin_preview(topic, course_id, None);
    }

    pub(super) fn preview_member(&mut self, index: usize, crc: u32, name: String) {
        let Some(parent) = self.doc_preview.take() else {
            return;
        };
        let course_id = parent.course_id;
        let mut topic = (*parent.topic).clone();
        topic.url = format!("zip:{}/{index}/{crc}/{name}", topic.topic_id);
        topic.topic_id = cache::assignment_file_id(&topic.url);
        topic.title = name;
        topic.activity_type = None;
        topic.tool_item_id = None;
        self.begin_preview(
            Arc::new(topic),
            course_id,
            Some((Box::new(parent), index, crc)),
        );
    }

    pub(super) fn begin_preview(
        &mut self,
        topic: Arc<Topic>,
        course_id: Option<u64>,
        archive_parent: Option<(Box<DocPreview>, usize, u32)>,
    ) {
        let course_id = course_id.or_else(|| self.course.as_ref().map(|c| c.id));
        let mut kind = topic.kind();
        if (kind == "FILE" || kind == "LINK")
            && let Some(ext) = topic.title.rsplit('.').next()
            && !ext.is_empty()
            && ext.len() <= 6
            && ext != topic.title
        {
            kind = ext.to_ascii_uppercase();
        }
        self.clear_active_scroll();
        self.navigation += 1;
        let nav = self.navigation;
        // Keep only the visible, completed inspector preview. A linked file can
        // have a different topic ID. Interrupted page windows must reload on Back.
        let inspector = (self.view == View::Course && self.course_tab == CourseTab::Content)
            .then(|| self.selected_content_topic())
            .flatten()
            .and_then(|selected| {
                let id = selected.topic_id;
                match self.content_previews.get(&id)? {
                    ContentPreview::Html(_)
                    | ContentPreview::Pages {
                        source: preview::PageDocument::Pdf(_),
                        loading_more: false,
                        ..
                    } => self.content_previews.remove_entry(&id),
                    _ => None,
                }
            });
        // Stop any competing inline content preview renders or previous DocPreview worker jobs
        // so PdfRenderer / CPU aren't contended during inspectAspects.
        let (promoted, promoted_slides) = match self.content_previews.remove(&topic.topic_id) {
            Some(ContentPreview::Workbook(wb)) => (Some(wb), None),
            Some(ContentPreview::Pages {
                source: doc @ (preview::PageDocument::Slides(_) | preview::PageDocument::Word(_)),
                revision,
                ..
            }) if !revision.is_empty() && revision == cache::topic_revision(&topic) => {
                (None, Some(doc))
            }
            _ => (None, None),
        };
        let inherited_progress = self.content_preview_progress.get(&topic.topic_id).cloned();
        self.clear_inline_previews_keeping(Some(topic.topic_id));
        if let Some((id, preview)) = inspector {
            self.content_previews.insert(id, preview);
        }
        if let Some(prev) = &self.doc_preview {
            prev.active_render_gen.store(0, Ordering::Relaxed);
            prev.download_cancel.store(true, Ordering::Release);
            #[cfg(target_os = "android")]
            if let Some(preview::PageDocument::Pdf(path)) = &prev.document {
                android_bridge::close_pdf(path);
            }
        }
        self.page_worker = None;
        if archive_parent.is_none()
            && let Some(cid) = course_id
        {
            self.remember_course_item(cid, topic.topic_id);
        }
        let (viewport_w, display_scale) = *self
            .preview_display
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let initial_raster_width = preview::preview_target_width_px(viewport_w, 1.0, display_scale);
        let active_render_gen = Arc::new(AtomicU64::new(1));
        self.doc_preview = Some(DocPreview {
            pending_nav: Some(nav),
            course_id,
            source: None,
            image: None,
            archive_parent,
            zip: None,
            closed_folders: HashSet::new(),
            topic: Arc::clone(&topic),
            kind: kind.clone(),
            local_path: None,
            player: None,
            scrub: None,
            document: promoted_slides,
            office: promoted,
            active_sheet: 0,
            text_mode: false,
            page_images: HashMap::new(),
            fresh_pages: HashSet::new(),
            in_flight_pages: (0..preview::INITIAL_RENDER_PAGES).collect(),
            failed_attempts: HashMap::new(),
            failed_pages: HashSet::new(),
            loaded_pages: 0,
            total_pages: 0,
            visible_range: (0, preview::INITIAL_RENDER_PAGES),
            desired_range: (0, preview::INITIAL_RENDER_PAGES),
            last_scroll_window: Arc::new(Mutex::new((0, preview::INITIAL_RENDER_PAGES))),
            media_playing: false,
            last_media_tick: None,
            page_label: LiveText::new(""),
            scroll_pos: Arc::new(Mutex::new(([0.0, 0.0], [1000.0, 700.0]))),
            page_layouts: Vec::new(),
            page_texts: Vec::new(),
            deferred_pages: HashSet::new(),
            bottoms: Default::default(),
            last_page: Default::default(),
            selection: None,
            drag_anchor: None,
            touch_selection: false,
            placed_highlights: Vec::new(),
            active_highlight: None,
            zoom: 1.0,
            zoom_target: 1.0,
            zoom_anchor: None,
            zoom_last_tick: None,
            zoom_reraster_at: None,
            raster_width: initial_raster_width,
            display_scale: preview::preview_display_scale(display_scale),
            zoom_gen: 1,
            render_gen: 1,
            active_render_gen: Arc::clone(&active_render_gen),
            download_cancel: Default::default(),
            match_index: 0,
            pending_page_jump: None,
            pending_media_seek: None,
            loading: true,
            loading_more: true,
            progress: inherited_progress.or_else(|| {
                Some(LoadProgress {
                    label: format!("Opening {}…", kind),
                    detail: None,
                    fraction: None,
                })
            }),
            error: None,
        });

        self.resume_pending_preview();
    }

    pub(super) fn resume_pending_preview(&mut self) {
        let Some(prev) = &mut self.doc_preview else {
            return;
        };
        let Some(nav) = prev.pending_nav else { return };
        if nav != self.navigation {
            return;
        }
        let rev = cache::topic_revision(&prev.topic);
        let existing = self
            .downloads
            .get_existing(prev.topic.topic_id, &rev)
            .or_else(|| {
                // Before startup finishes, a revision-specific cache hit is enough
                // to open the document without waiting for the manifest or network.
                if rev.is_empty() || (self.client.is_some() && !self.downloads.loading) {
                    return None;
                }
                let root = self
                    .client
                    .as_ref()
                    .map(|c| c.cache.clone())
                    .unwrap_or_else(cache::cache_dir);
                cache::resource_target_path(&root, &prev.topic).filter(|p| p.is_file())
            });
        let member = prev
            .archive_parent
            .as_ref()
            .map(|(parent, index, crc)| (parent.local_path.clone(), *index, *crc));
        if existing.is_none() && member.is_none() {
            let checking_cache = self.started_data_load && self.downloads.loading;
            let connecting = self.client.is_none()
                && (self.fetches.listing || self.auth_in_progress || self.checking_reauth);
            if checking_cache || connecting {
                if let Some(progress) = &mut prev.progress {
                    progress.label = if checking_cache {
                        "Checking downloaded files…"
                    } else {
                        "Connecting to LearningZone…"
                    }
                    .into();
                    progress.fraction = None;
                }
                return;
            }
        }
        prev.pending_nav = None;
        let promoted = prev.office.take();
        let promoted_slides = prev.document.take();
        let topic = Arc::clone(&prev.topic);
        let kind = prev.kind.clone();
        let initial_raster_width = prev.raster_width;
        let active_render_gen = Arc::clone(&prev.active_render_gen);
        let download_cancel = Arc::clone(&prev.download_cancel);
        let client = self.client.clone();
        let cache_limit = self.state.preview_cache_limit_mb;
        let colors = preview::listing::source_colors();
        self.spawn_dedicated(move |tx, waker| {
            let send = |m: AppMsg| {
                let _ = tx.send_blocking(m);
                if let Some(w) = &waker {
                    w();
                }
            };
            let send_prog = |label: String, detail: Option<String>, fraction: Option<f32>| {
                send(AppMsg::DocPreviewProgress {
                    nav,
                    progress: LoadProgress {
                        label,
                        detail,
                        fraction,
                    },
                });
            };
            if active_render_gen.load(Ordering::Relaxed) == 0 {
                return;
            }
            if kind == "MP4"
                && topic.file()
                && existing.is_none()
                && member.is_none()
                && let Some(c) = &client
            {
                send_prog("Starting video…".into(), None, None);
                preview::media::prepare();
                if let Ok(stream) = c.video_stream(&topic) {
                    if active_render_gen.load(Ordering::Relaxed) != 0 {
                        send(AppMsg::VideoStream {
                            nav,
                            stream: Box::new(stream),
                        });
                    }
                    return;
                }
            }
            let local = if let Some((path, index, crc)) = member {
                path.ok_or_else(|| anyhow::anyhow!("Missing ZIP file"))
                    .and_then(|path| {
                        preview::archive::preview_member(
                            &path,
                            index,
                            crc,
                            &topic.title,
                            &preview::preview_target_dir(topic.topic_id, &rev).join("source"),
                            cache_limit,
                        )
                    })
            } else {
                match existing {
                    Some(p) => {
                        send_prog(format!("Reading cached {}…", kind), None, None);
                        Ok(p)
                    }
                    None => match client {
                        Some(c) if api::is_assignment_file_url(&topic.url) => {
                            let k = kind.clone();
                            let mut meter = crate::DownloadMeter::default();
                            c.download_assignment_file_with_progress(
                                &topic.title,
                                &topic.url,
                                false,
                                |dl, total| {
                                    let detail = meter.detail(dl, total);
                                    let frac = total
                                        .filter(|&t| t > 0)
                                        .map(|t| (dl as f32 / t as f32).clamp(0.0, 1.0));
                                    send_prog(format!("Downloading {k}…"), detail, frac);
                                },
                            )
                        }
                        Some(c) => {
                            let k = kind.clone();
                            let mut meter = crate::DownloadMeter::default();
                            c.download_with_progress_cancel(
                                &topic,
                                Some(&download_cancel),
                                |dl, total| {
                                    let detail = meter.detail(dl, total);
                                    let frac = total
                                        .filter(|&t| t > 0)
                                        .map(|t| (dl as f32 / t as f32).clamp(0.0, 1.0));
                                    send_prog(format!("Downloading {k}…"), detail, frac);
                                },
                            )
                        }
                        None => Err(anyhow::anyhow!("Offline and file not cached locally")),
                    },
                }
            };
            let local_path = match local {
                Ok(p) => p,
                Err(e) => {
                    send(AppMsg::DocPreviewReady {
                        nav,
                        local_path: PathBuf::new(),
                        document: None,
                        office: None,
                        total_pages: 0,
                        layouts: Vec::new(),
                        error: Some(e.to_string()),
                    });
                    return;
                }
            };

            if active_render_gen.load(Ordering::Relaxed) == 0 {
                return;
            }
            if kind == "ZIP" || preview::listing::is_source(&kind) {
                let result = if kind == "ZIP" {
                    preview::archive::list(&local_path)
                        .map(|listing| AppMsg::ZipReady { nav, listing })
                } else {
                    std::fs::File::open(&local_path)
                        .map_err(anyhow::Error::from)
                        .and_then(preview::listing::read_source)
                        .map(|source| {
                            // Ready before the first frame needs it.
                            let lang = preview::listing::source_lang(&topic.title, &kind);
                            source.highlighted_chunks(lang, colors);
                            AppMsg::SourceReady { nav, source }
                        })
                };
                let error = result.map(send).err().map(|e| e.to_string());
                send(AppMsg::DocPreviewReady {
                    nav,
                    local_path,
                    document: None,
                    office: None,
                    total_pages: 0,
                    layouts: vec![],
                    error,
                });
                return;
            }
            if preview::media::supported(&kind) || preview::archive::image_kind(&kind) {
                if preview::media::supported(&kind) {
                    preview::media::prepare();
                }
                send(AppMsg::DocPreviewReady {
                    nav,
                    local_path,
                    document: None,
                    office: None,
                    total_pages: 0,
                    layouts: vec![],
                    error: None,
                });
                return;
            }
            if active_render_gen.load(Ordering::Relaxed) == 0 {
                return;
            }
            if office::is_native_office(&kind) {
                send_prog(format!("Parsing {} spreadsheet…", kind), None, None);
                match promoted.map_or_else(
                    || office::parse_office_file(&local_path, topic.topic_id, &rev, &kind),
                    Ok,
                ) {
                    Ok(doc) => {
                        send(AppMsg::DocPreviewReady {
                            nav,
                            local_path,
                            document: None,
                            office: Some(doc),
                            total_pages: 0,
                            layouts: Vec::new(),
                            error: None,
                        });
                    }
                    Err(e) => {
                        send(AppMsg::DocPreviewReady {
                            nav,
                            local_path,
                            document: None,
                            office: None,
                            total_pages: 0,
                            layouts: Vec::new(),
                            error: Some(e.to_string()),
                        });
                    }
                }
                return;
            }

            if kind != "PDF" {
                send_prog(
                    format!("Preparing {kind}…"),
                    Some("Preparing document layout".into()),
                    None,
                );
            } else {
                send_prog("Preparing PDF…".into(), None, None);
            }
            if active_render_gen.load(Ordering::Relaxed) == 0 {
                return;
            }
            let document = match promoted_slides.map_or_else(
                || {
                    preview::prepare_pages(
                        &local_path,
                        topic.topic_id,
                        &rev,
                        &kind,
                        cache_limit,
                        || active_render_gen.load(Ordering::Relaxed) != 0,
                    )
                    .and_then(|source| source.open())
                },
                Ok,
            ) {
                Ok(p) => p,
                Err(e) => {
                    send(AppMsg::DocPreviewReady {
                        nav,
                        local_path,
                        document: None,
                        office: None,
                        total_pages: 0,
                        layouts: Vec::new(),
                        error: Some(e.to_string()),
                    });
                    return;
                }
            };

            send_prog("Inspecting pages…".into(), None, None);
            // Fast aspect-only pass first so the document opens immediately without blocking on
            // full text/link extraction across all pages.
            if active_render_gen.load(Ordering::Relaxed) == 0 {
                return;
            }
            let (total_pages, aspects) = match document.aspects() {
                Ok(res) => res,
                Err(e) => {
                    send(AppMsg::DocPreviewReady {
                        nav,
                        local_path,
                        document: Some(document),
                        office: None,
                        total_pages: 0,
                        layouts: Vec::new(),
                        error: Some(e.to_string()),
                    });
                    return;
                }
            };
            let layouts: Vec<preview::PdfPageLayout> = aspects
                .into_iter()
                .map(|aspect| preview::PdfPageLayout {
                    aspect,
                    words: Vec::new(),
                    links: Vec::new(),
                })
                .collect();

            send(AppMsg::DocPreviewReady {
                nav,
                local_path,
                document: Some(document.clone()),
                office: None,
                total_pages,
                layouts,
                error: None,
            });

            // This thread has the document open, so it draws the first page soonest. The page
            // workers share the rest once it reports back. Android draws one page at a time.
            let initial_end = total_pages.min(if cfg!(target_os = "android") {
                preview::INITIAL_RENDER_PAGES
            } else {
                1
            });
            let initial_pages: Vec<usize> = (0..initial_end).collect();
            let initial_w = initial_raster_width;
            let _ = document.stream(
                &initial_pages,
                initial_w,
                || active_render_gen.load(Ordering::Relaxed) == 1,
                |ix, px, aspect| {
                    if active_render_gen.load(Ordering::Relaxed) != 1 {
                        return false;
                    }
                    send(AppMsg::DocPreviewPage {
                        nav,
                        zoom_gen: 1,
                        page_ix: ix,
                        image: px.tiles(),
                        aspect,
                    });
                    true
                },
            );
            if active_render_gen.load(Ordering::Relaxed) == 1 {
                send(AppMsg::DocPreviewBatchDone {
                    nav,
                    render_gen: 1,
                    requested_pages: initial_pages,
                });
            }

            // Text mode needs the whole document, including slides outside the viewport.
            let active = || active_render_gen.load(Ordering::Relaxed) != 0;
            if active()
                && let Ok(full_layouts) = document.layouts(active)
            {
                send(AppMsg::DocPreviewLayoutsReady {
                    nav,
                    layouts: full_layouts,
                });
            }
        });
    }

    /// Renders any missing or stale-zoom pages within the current visible + lookahead range.
    pub fn ensure_preview_pages(&mut self) {
        let Some(prev) = &mut self.doc_preview else {
            return;
        };
        if prev.total_pages == 0 {
            return;
        }
        let Some(document) = prev.document.clone() else {
            return;
        };
        let (viewport_w, display_scale) = *self
            .preview_display
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let requested_w = preview::preview_target_width_px(viewport_w, prev.zoom, display_scale);
        prev.display_scale = preview::preview_display_scale(display_scale);
        let zoom_settled =
            (prev.zoom_target - prev.zoom).abs() <= 0.0008 && prev.zoom_reraster_at.is_none();
        // Zooming out brings more pages into view. Left at the zoomed-in size until the zoom
        // settles, each would cost many times the memory it needs.
        let oversized = requested_w * 2.0 < prev.raster_width;
        if (zoom_settled || oversized)
            && preview::preview_resolution_changed(prev.raster_width, requested_w)
            && {
                let widest = preview::widest_raster(prev.page_layouts.iter().map(|l| l.aspect));
                preview::preview_resolution_changed(
                    prev.raster_width.min(widest),
                    requested_w.min(widest),
                )
            }
        {
            // Keep existing images visible while replacing them at the new density.
            // Cancel old-size batches so they cannot overwrite the sharper pages.
            prev.zoom_gen += 1;
            prev.render_gen += 1;
            prev.active_render_gen
                .store(prev.render_gen, Ordering::Relaxed);
            prev.raster_width = requested_w;
            prev.page_images
                .retain(|ix, _| (prev.visible_range.0..prev.visible_range.1).contains(ix));
            prev.fresh_pages.clear();
            prev.deferred_pages.clear();
            prev.in_flight_pages.clear();
            prev.failed_attempts.clear();
            prev.failed_pages.clear();
            prev.loading_more = false;
        }
        let start = prev.desired_range.0.min(prev.total_pages);
        let end = prev.desired_range.1.min(prev.total_pages);
        let vis_start = prev.visible_range.0.min(prev.total_pages);
        let vis_end = prev.visible_range.1.min(prev.total_pages);
        let mut missing: Vec<usize> = (start..end)
            .filter(|ix| {
                !prev.fresh_pages.contains(ix)
                    && !prev.failed_pages.contains(ix)
                    && (!prev.deferred_pages.contains(ix) || (vis_start..vis_end).contains(ix))
            })
            .collect();
        if missing.is_empty() {
            return;
        }
        // Prioritize currently visible pages closest to the viewport center, then lookahead pages.
        let vis_center = (vis_start + vis_end) / 2;
        missing.sort_by_key(|&ix| {
            let is_vis = ix >= vis_start && ix < vis_end;
            (!is_vis, ix.abs_diff(vis_center))
        });

        if prev.loading_more {
            // If all missing *visible* pages are already in flight, wait for the current batch.
            // Otherwise the user scrolled/zoomed away: preempt the stale offscreen batch!
            let needs_preempt = missing
                .iter()
                .any(|&ix| ix >= vis_start && ix < vis_end && !prev.in_flight_pages.contains(&ix));
            if !needs_preempt {
                return;
            }
            prev.render_gen += 1;
            prev.active_render_gen
                .store(prev.render_gen, Ordering::Relaxed);
            prev.in_flight_pages.clear();
        }

        prev.loading_more = true;
        prev.in_flight_pages = missing.iter().copied().collect();
        let nav = self.navigation;
        let zoom_gen = prev.zoom_gen;
        let render_gen = prev.render_gen;
        let active_gen = Arc::clone(&prev.active_render_gen);
        let target_w = prev.raster_width;
        let tx = self.tx_msg.clone();
        let waker = self.waker.clone();
        let worker = self
            .page_worker
            .get_or_insert_with(|| PageRenderWorker::new(tx, waker));
        worker.submit(PageRenderJob {
            nav,
            document,
            pages: missing,
            target_w,
            zoom_gen,
            render_gen,
            active_gen,
        });
    }

    /// Sets a new multiplicative zoom target (or resets to 1.0 when `factor <= 0.0`)
    /// and animates smoothly via `tick_preview_zoom` in `poll`.
    pub fn set_preview_zoom_target(&mut self, factor: f32, anchor: Option<(f32, f32)>) {
        let Some(prev) = &mut self.doc_preview else {
            return;
        };
        let next_target = if factor <= 0.0 {
            1.0
        } else {
            (prev.zoom_target * factor).clamp(0.25, 10.0)
        };
        if (next_target - prev.zoom_target).abs() < 0.0005
            && (next_target - prev.zoom).abs() < 0.0005
        {
            return;
        }
        prev.zoom_target = next_target;
        prev.zoom_anchor = anchor;
        if let Some(w) = &self.waker {
            w();
        }
    }

    /// Applies an immediate zoom step (for 1:1 native trackpad/touchscreen pinch gestures).
    /// Defers re-rasterization until the pinch settles (~160ms) so active pinches stay 60/120fps
    /// and never spawn overlapping render jobs.
    pub fn adjust_preview_zoom_immediate(
        &mut self,
        factor: f32,
        anchor: Option<(f32, f32)>,
        tx: &mut Tx,
    ) {
        let Some(prev) = &self.doc_preview else {
            return;
        };
        let next = if factor <= 0.0 {
            1.0
        } else {
            (prev.zoom * factor).clamp(0.25, 10.0)
        };
        if let Some(pr) = &mut self.doc_preview {
            pr.zoom_target = next;
            pr.zoom_anchor = anchor;
            pr.zoom_last_tick = None;
            pr.zoom_reraster_at = Some(Instant::now() + Duration::from_millis(160));
        }
        self.apply_preview_zoom_value(next, anchor, tx, false);
        if let Some(w) = &self.waker {
            w();
        }
    }

    /// Steps the smooth zoom animation toward `zoom_target` each frame in `poll`.
    pub(super) fn tick_preview_zoom(&mut self, now_secs: f64, tx: &mut Tx) -> bool {
        let Some(prev) = &mut self.doc_preview else {
            return false;
        };
        let diff = prev.zoom_target - prev.zoom;
        if diff.abs() <= 0.0008 {
            prev.zoom_last_tick = None;
            if let Some(deadline) = prev.zoom_reraster_at {
                if Instant::now() >= deadline {
                    prev.zoom_reraster_at = None;
                    let settled_zoom = prev.zoom;
                    self.settle_preview_zoom_reraster(settled_zoom);
                    return true;
                }
                tx.wake_after(deadline.saturating_duration_since(Instant::now()));
            }
            return false;
        }
        let dt = prev
            .zoom_last_tick
            .map(|t| (now_secs - t).clamp(0.001, 0.05) as f32)
            .unwrap_or(1.0 / 60.0);
        prev.zoom_last_tick = Some(now_secs);
        let alpha = 1.0 - (-dt * 14.0).exp();
        let settled = diff.abs() < 0.002;
        let next = if settled {
            prev.zoom_target
        } else {
            prev.zoom + diff * alpha
        };
        let anchor = prev.zoom_anchor;
        if settled {
            prev.zoom_last_tick = None;
            prev.zoom_reraster_at = None;
        }
        self.apply_preview_zoom_value(next, anchor, tx, settled);
        if !settled {
            tx.instant();
            tx.wake_after(Duration::ZERO);
        }
        true
    }

    pub(super) fn settle_preview_zoom_reraster(&mut self, _next: f32) {
        if let Some(prev) = &mut self.doc_preview {
            prev.sync_ranges_from_scroll();
        }
        // Refresh in either direction so settled text is rasterized at device size.
        self.ensure_preview_pages();
    }

    pub(super) fn apply_preview_zoom_value(
        &mut self,
        next: f32,
        anchor: Option<(f32, f32)>,
        tx: &mut Tx,
        allow_reraster: bool,
    ) {
        let Some(prev) = &mut self.doc_preview else {
            return;
        };
        let old_zoom = prev.zoom;
        if (next - old_zoom).abs() < 0.0001 && !allow_reraster {
            return;
        }
        // Keep the document point under the cursor / viewport center pinned in place.
        if let Ok(mut guard) = prev.scroll_pos.lock() {
            let (offset, viewport) = *guard;
            let (ax, ay) = anchor.unwrap_or((viewport[0] * 0.5, viewport[1] * 0.5));
            let base_w = viewport[0].max(240.0);
            let old_w = preview::preview_page_width(base_w, old_zoom, prev.display_scale);
            let new_w = preview::preview_page_width(base_w, next, prev.display_scale);
            let ratio = new_w / old_w;
            let old_left = ((viewport[0] - old_w) * 0.5).max(0.0);
            let new_left = ((viewport[0] - new_w) * 0.5).max(0.0);
            let new_content_w = new_w.max(viewport[0]);
            let max_x = (new_content_w - viewport[0]).max(0.0);
            let page_x = offset[0] + ax - old_left;
            let new_x = (new_left + page_x * ratio - ax).clamp(0.0, max_x);
            let new_y = ((offset[1] + ay) * ratio - ay).max(0.0);
            *guard = ([new_x, new_y], viewport);
            tx.scroll_to_instant("scroll/preview", new_x, new_y);
        }

        prev.zoom = next;
        // Zooming out can bring additional pages into view even when the zoom delta is too small
        // to trigger a full re-raster; always resync visible/desired ranges and page label.
        prev.sync_ranges_from_scroll();
        if !allow_reraster {
            return;
        }
        self.settle_preview_zoom_reraster(next);
    }

    /// Smoothly scrolls the PDF viewer to the previous (`-1`) or next (`+1`) page.
    pub fn step_preview_page(&mut self, delta: isize, tx: &mut Tx) {
        let Some(prev) = &self.doc_preview else {
            return;
        };
        if prev.total_pages == 0 {
            return;
        }
        if let Ok(mut guard) = prev.scroll_pos.lock() {
            let (offset, viewport) = *guard;
            let base_w = viewport[0].max(240.0);
            let page_w = preview::preview_page_width(base_w, prev.zoom, prev.display_scale);
            let mut tops = Vec::with_capacity(prev.total_pages);
            let mut bottoms = Vec::with_capacity(prev.total_pages);
            let mut y = 0.0f32;
            for ix in 0..prev.total_pages {
                let aspect = prev.page_layouts.get(ix).map_or(1.414, |l| l.aspect);
                let h = preview::preview_page_height(page_w, aspect, prev.display_scale);
                tops.push(y);
                y += h;
                bottoms.push(y);
            }
            let cur_ix = preview::compute_page_indicator(offset[1], viewport[1], 0.0, &bottoms);
            let target_ix =
                (cur_ix as isize + delta).clamp(0, prev.total_pages as isize - 1) as usize;
            let target_y = tops[target_ix];
            guard.0[1] = target_y;
            tx.scroll_to("scroll/preview", offset[0], target_y);
        }
    }

    /// Returns the 0-based page/slide index currently visible in the active document preview.
    pub fn current_preview_page(&self) -> Option<usize> {
        let prev = self.doc_preview.as_ref()?;
        if prev.total_pages == 0 {
            return None;
        }
        Some(
            prev.last_page
                .load(Ordering::Relaxed)
                .min(prev.total_pages.saturating_sub(1)),
        )
    }

    /// Scrolls the active document preview to 0-based `target_ix` (or queues the jump if still loading).
    pub fn jump_preview_to_page(&mut self, target_ix: usize, tx: Option<&mut Tx>) {
        let Some(prev) = &mut self.doc_preview else {
            return;
        };
        if prev.total_pages == 0 {
            prev.pending_page_jump = Some(target_ix);
            return;
        }
        let target_ix = target_ix.min(prev.total_pages - 1);
        prev.pending_page_jump = None;
        let Ok(mut guard) = prev.scroll_pos.lock() else {
            return;
        };
        let (offset, viewport) = *guard;
        let base_w = viewport[0].max(240.0);
        let page_w = preview::preview_page_width(base_w, prev.zoom, prev.display_scale);
        let bottoms = prev.page_bottoms(page_w, prev.display_scale);
        let target_y = if target_ix == 0 {
            0.0
        } else {
            bottoms[target_ix - 1]
        };
        guard.0[1] = target_y;
        prev.last_page.store(target_ix, Ordering::Relaxed);
        prev.page_label
            .set(format!("{} / {}", target_ix + 1, prev.total_pages));
        if let Some(tx) = tx {
            tx.scroll_to("scroll/preview", offset[0], target_y);
        }
    }

    /// Jumps to a topic and opens it at a specific 0-based page or slide index.
    pub fn jump_to_topic_at_page(&mut self, course_id: u64, topic_id: u64, page_ix: usize) {
        self.jump_to_topic(course_id, topic_id);
        if let Some(prev) = &mut self.doc_preview {
            prev.pending_page_jump = Some(page_ix);
        }
    }

    /// Persists the current media player's playback position so lectures resume where you left off.
    pub fn save_current_media_position(&mut self) {
        let Some(prev) = &self.doc_preview else {
            return;
        };
        let Some(player) = &prev.player else {
            return;
        };
        let tid = prev.topic.topic_id;
        let pos = player.time();
        let dur = player.duration().unwrap_or(0.0);
        if dur > 0.0 && pos >= (dur - 10.0).max(0.0) {
            if self.state.media_positions.remove(&tid).is_some() {
                self.state.save();
            }
        } else if pos >= 5.0 {
            let changed = self
                .state
                .media_positions
                .get(&tid)
                .is_none_or(|old| (old - pos).abs() >= 3.0);
            if changed {
                self.state.media_positions.insert(tid, pos);
                self.state.save();
            }
        }
    }

    pub fn close_doc_preview(&mut self) {
        self.save_current_media_position();
        if let Some(prev) = &self.doc_preview {
            prev.active_render_gen.store(0, Ordering::Relaxed);
            prev.download_cancel.store(true, Ordering::Release);
            #[cfg(target_os = "android")]
            if let Some(preview::PageDocument::Pdf(path)) = &prev.document {
                android_bridge::close_pdf(path);
            }
        }
        self.page_worker = None;
        let closed = self.doc_preview.take().is_some();
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        if closed {
            self.spawn_bulk(|_, _| {
                // SAFETY: glibc's allocator trim operation is thread-safe.
                unsafe {
                    libc::malloc_trim(0);
                }
            });
        }
        #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
        let _ = closed;
    }

    pub fn preview_selected_text(&self) -> Option<String> {
        let prev = self.doc_preview.as_ref()?;
        let sel = prev.selection?;
        let ((sp, _), (ep, _)) = sel.ordered();
        let mut parts = Vec::new();
        for page_ix in sp..=ep {
            let Some(layout) = prev.page_layouts.get(page_ix) else {
                continue;
            };
            if let Some((start, end)) = sel.page_range(page_ix, layout.words.len()) {
                let txt = layout.extract_text(start, end);
                if !txt.is_empty() {
                    parts.push(txt);
                }
            }
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join("\n\n"))
        }
    }

    pub fn select_all_preview_text(&mut self) -> bool {
        let Some(prev) = &mut self.doc_preview else {
            return false;
        };
        let first = prev
            .page_layouts
            .iter()
            .enumerate()
            .find(|(_, l)| !l.words.is_empty())
            .map(|(p, _)| (p, 0));
        let last = prev
            .page_layouts
            .iter()
            .enumerate()
            .rev()
            .find(|(_, l)| !l.words.is_empty())
            .map(|(p, l)| (p, l.words.len() - 1));
        if let (Some(anchor), Some(focus)) = (first, last) {
            prev.selection = Some(PdfSelection {
                anchor,
                focus,
                dragging: false,
            });
            true
        } else {
            false
        }
    }
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;

    /// Opens a long PDF with the real render worker behind it.
    fn open(name: &str) -> (rune::Runtime<RustZone>, PathBuf) {
        let text = (0..4000).map(|n| format!("Line {n}\n")).collect::<String>();
        let path = std::env::temp_dir().join(format!("rustzone-{name}-{}.pdf", std::process::id()));
        std::fs::write(&path, preview::listing::plain_text_to_pdf(&text)).unwrap();
        let (total, aspects) = preview::inspect_pdf_aspects(&path).unwrap();
        assert!(total > 40, "{total} pages");
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((1400.0, 900.0), 1.0);
        let document = preview::PageDocument::Pdf(path.clone());
        rt.update(move |s, tx| {
            crate::demo_scene_viewer(s, "pdf");
            let prev = s.doc_preview.as_mut().unwrap();
            prev.document = Some(document);
            prev.total_pages = total;
            prev.page_layouts = aspects
                .into_iter()
                .map(|aspect| preview::PdfPageLayout {
                    aspect,
                    ..Default::default()
                })
                .collect();
            prev.page_images.clear();
            prev.fresh_pages.clear();
            prev.in_flight_pages.clear();
            prev.loading_more = false;
            tx.instant();
        });
        (rt, path)
    }

    /// Polls until no render is outstanding.
    fn settle(rt: &mut rune::Runtime<RustZone>) {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            rt.update(|s, tx| {
                s.poll(0.0, tx);
            });
            let prev = rt.state.doc_preview.as_ref().unwrap();
            if !prev.loading_more && !prev.page_images.is_empty() {
                return;
            }
            assert!(Instant::now() < end, "pages did not render");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn zoom_to(rt: &mut rune::Runtime<RustZone>, zoom: f32, settled: bool) {
        rt.update(move |s, tx| {
            s.doc_preview.as_mut().unwrap().zoom_target = zoom;
            s.apply_preview_zoom_value(zoom, None, tx, settled);
        });
    }

    #[test]
    fn zooming_past_the_sharpest_raster_does_not_render_again() {
        let (mut rt, path) = open("zoom-cap");
        zoom_to(&mut rt, 6.0, true);
        settle(&mut rt);
        let rendered = rt.state.doc_preview.as_ref().unwrap().zoom_gen;
        for zoom in [8.0, 10.0, 7.0] {
            zoom_to(&mut rt, zoom, true);
            settle(&mut rt);
        }
        assert_eq!(rt.state.doc_preview.as_ref().unwrap().zoom_gen, rendered);
        zoom_to(&mut rt, 1.0, true);
        settle(&mut rt);
        assert!(rt.state.doc_preview.as_ref().unwrap().zoom_gen > rendered);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn pages_revealed_while_zooming_out_are_not_rendered_at_the_old_size() {
        let (mut rt, path) = open("zoom-out");
        zoom_to(&mut rt, 6.0, true);
        settle(&mut rt);
        zoom_to(&mut rt, 0.5, false);
        rt.update(|s, _| {
            // Still easing towards a smaller zoom.
            s.doc_preview.as_mut().unwrap().zoom_target = 0.25;
            s.ensure_preview_pages();
        });
        let prev = rt.state.doc_preview.as_ref().unwrap();
        assert!(prev.raster_width < 1000.0, "{}", prev.raster_width);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn page_workers_draw_every_page_then_report_once() {
        let (rt, path) = open("workers");
        let (tx, rx) = async_channel::unbounded();
        let mut worker = PageRenderWorker::new(tx, None);
        let active_gen = Arc::new(AtomicU64::new(1));
        let mut submit = |render_gen, pages: Vec<usize>| {
            active_gen.store(render_gen, Ordering::Relaxed);
            worker.submit(PageRenderJob {
                nav: 1,
                document: preview::PageDocument::Pdf(path.clone()),
                pages,
                target_w: 400.0,
                zoom_gen: render_gen,
                render_gen,
                active_gen: Arc::clone(&active_gen),
            });
        };
        // The first batch is replaced straight away, so it must never report.
        submit(1, (0..30).collect());
        submit(2, vec![7, 3, 5, 9_999, 1]);
        let mut drawn = Vec::new();
        loop {
            match rx.recv_blocking().unwrap() {
                AppMsg::DocPreviewPage {
                    zoom_gen: 2,
                    page_ix,
                    ..
                } => drawn.push(page_ix),
                AppMsg::DocPreviewBatchDone {
                    render_gen,
                    requested_pages,
                    ..
                } => {
                    assert_eq!((render_gen, requested_pages.len()), (2, 5));
                    break;
                }
                _ => {}
            }
        }
        drawn.sort_unstable();
        assert_eq!(drawn, [1, 3, 5, 7]);
        drop((worker, rt));
        // Workers let go of the channel once closed, with nothing more to say.
        while let Ok(msg) = rx.recv_blocking() {
            assert!(!matches!(msg, AppMsg::DocPreviewBatchDone { .. }));
        }
        std::fs::remove_file(path).ok();
    }
}
