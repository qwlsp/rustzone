use crate::{
    AppMsg, RustZone,
    api::{Client, strip_html_plain},
    motion,
    theme::palette,
    ui::{
        button, button_accent, caption, divider_subtle, font_ui, icon, icon_button, loading_state,
        r_lg, r_sm, rgb, scroll_spec, tint,
    },
};
use anyhow::{Context, Result};
use rune::{Cursor, El, TextEdit, col, el, row, text, text_input};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tool {
    Updates,
    QuizList,
    QuizMenu(u64),
    Questions(u64),
    Access(u64),
    Attempts(u64),
    Gradebook,
    Grades(u64),
    Forums,
    Topics(u64),
    Posts(u64, u64),
    Thread(u64, u64, u64),
    Groups,
    Members(u64),
    Checklists,
    Items(u64),
    Surveys,
    Rubrics,
    Rubric(u64),
}
use Tool::*;
mod quizzes;

impl Tool {
    fn path(self, client: &Client, c: u64) -> String {
        let le = format!("/d2l/api/le/{}/{c}", client.le);
        let groups = format!("/d2l/api/lp/{}/{c}/groupcategories/", client.lp);
        let forums = format!("{le}/discussions/forums/");
        match self {
            Updates => format!("{le}/updates/myUpdates"),
            QuizList => format!("{le}/quizzes/"),
            QuizMenu(id) => format!("{le}/quizzes/{id}"),
            Questions(id) => format!("{le}/quizzes/{id}/questions/"),
            Access(id) => format!("{le}/quizzes/{id}/specialaccess/"),
            Attempts(id) => format!("{le}/quizzes/{id}/attempts/"),
            Gradebook => format!("{le}/grades/"),
            Grades(id) => format!("{le}/grades/{id}/values/"),
            Forums => forums,
            Topics(f) => format!("{forums}{f}/topics/"),
            Thread(f, t, _) | Posts(f, t) => format!("{forums}{f}/topics/{t}/posts/"),
            Groups => groups,
            Members(g) => format!("{groups}{g}/groups/"),
            Checklists => format!("{le}/checklists/"),
            Items(i) => format!("{le}/checklists/{i}/items/"),
            Surveys => format!("{le}/surveys/"),
            Rubrics => format!("{le}/dropbox/folders/"),
            Rubric(i) => format!("{le}/rubrics/?objectType=Dropbox&objectId={i}"),
        }
    }
    fn load(self, client: &Client, c: u64) -> Result<Vec<Value>> {
        if matches!(
            self,
            Gradebook | Grades(_) | QuizList | QuizMenu(_) | Questions(_) | Access(_) | Attempts(_)
        ) {
            anyhow::ensure!(client.is_lecturer(c), "Teaching access required");
        }
        let path = self.path(client, c);
        // For Members, run groups/ in parallel with selfEnrollmentAvailable, whoami, and classlist.
        let mut members_extra: Option<(Vec<Value>, Option<u64>, Vec<Value>)> = None;
        let data: Value = if let Thread(_, _, id) = self {
            client.json(&format!("{path}?threadId={id}"))?
        } else if matches!(self, Members(_)) {
            let available_path = format!(
                "/d2l/api/lp/{}/{c}/groups/selfEnrollmentAvailable",
                client.lp
            );
            let root = format!("/d2l/api/le/{}/{c}/classlist/", client.le);
            let paged = format!("{root}paged/");
            let (groups, avail, me, people) = std::thread::scope(|s| {
                let avail_h = s.spawn(|| {
                    crate::lecturer_manage::collect_pages(&available_path, &available_path, |p| {
                        client.json(p)
                    })
                    .unwrap_or_default()
                });
                let me_h = s.spawn(|| client.whoami_user_id());
                let people_h = s.spawn(|| {
                    crate::lecturer_manage::collect_pages(&paged, &root, |p| client.json(p))
                        .unwrap_or_default()
                });
                let groups = client.json::<Value>(&path);
                (
                    groups,
                    avail_h.join().unwrap_or_default(),
                    me_h.join().ok().flatten(),
                    people_h.join().unwrap_or_default(),
                )
            });
            members_extra = Some((avail, me, people));
            groups?
        } else {
            client.json(&path)?
        };
        if self == Updates {
            return Ok([
                ("UnreadDiscussions", "Unread discussions"),
                ("UnreadAssignmentFeedback", "Unread feedback"),
                ("UnattemptedQuizzes", "Unattempted quizzes"),
                ("UnreadAssignmentSubmissions", "Unread submissions"),
                ("UngradedQuizzes", "Ungraded quizzes"),
                ("UnapprovedDiscussions", "Discussions awaiting approval"),
            ]
            .into_iter()
            .filter_map(|(key, label)| {
                data[key]
                    .as_u64()
                    .filter(|n| *n > 0)
                    .map(|n| json!({"Name":format!("{label}: {n}")}))
            })
            .collect());
        }
        if matches!(self, QuizMenu(_)) {
            return Ok(vec![data]);
        }
        let mut rows = if let Value::Array(rows) = data {
            rows
        } else {
            let mut first = Some(data);
            crate::lecturer_manage::collect_pages(&path, &path, |p| match first.take() {
                Some(v) => Ok(v),
                None => client.json(p),
            })?
        };
        rows.retain(|r| r["IsDeleted"] != true);
        if matches!(self, Posts(..)) {
            let mut counts = std::collections::HashMap::new();
            for post in &rows {
                if let Some(thread) = post["ThreadId"].as_u64() {
                    *counts.entry(thread).or_insert(0usize) += 1;
                }
            }
            let mut seen = std::collections::HashSet::new();
            rows.sort_by_key(|r| {
                (
                    !r["ParentPostId"].is_null(),
                    std::cmp::Reverse(r["DatePosted"].as_str().unwrap_or("").to_owned()),
                )
            });
            rows.retain_mut(|r| {
                let Some(id) = r["ThreadId"].as_u64().or_else(|| r["PostId"].as_u64()) else {
                    return false;
                };
                r["ThreadId"] = json!(id);
                r["PostCount"] = json!(counts.get(&id).copied().unwrap_or(1));
                seen.insert(id)
            });
        }
        if let Thread(_, _, id) = self {
            rows.retain(|r| r["ThreadId"] == id || r["PostId"] == id);
            rows.sort_by_key(|r| r["PostId"].as_u64());
        }
        if let Members(category) = self {
            let (available, me, people) = members_extra.unwrap_or_default();
            let names_by_id: std::collections::HashMap<_, _> = people
                .iter()
                .filter_map(|p| {
                    Some((
                        p["Identifier"].to_string().trim_matches('"').to_owned(),
                        p["DisplayName"].as_str()?,
                    ))
                })
                .collect();
            for group in &mut rows {
                group["CanJoin"] =
                    json!(
                        available.iter().any(|v| v["GroupCategoryId"] == category
                            && v["GroupId"] == group["GroupId"])
                    );
                group["Joined"] = json!(me.is_some_and(|id| {
                    group["Enrollments"]
                        .as_array()
                        .is_some_and(|ids| ids.contains(&json!(id)))
                }));
                let names: Vec<_> = group["Enrollments"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|id| {
                        names_by_id
                            .get(id.to_string().trim_matches('"'))
                            .copied()
                            .map(str::to_owned)
                            .unwrap_or_else(|| format!("Member {id}"))
                    })
                    .collect();
                group["Members"] = json!(names.join(", "));
            }
        }
        Ok(rows)
    }
    fn child(self, r: &Value) -> Option<Tool> {
        Some(match self {
            QuizList => QuizMenu(r["QuizId"].as_u64()?),
            Gradebook => Grades(
                r["Id"]
                    .as_u64()
                    .or_else(|| r["Id"].as_str()?.parse().ok())?,
            ),
            Forums => Topics(r["ForumId"].as_u64()?),
            Topics(f) => Posts(f, r["TopicId"].as_u64()?),
            Posts(f, t) => Thread(f, t, r["ThreadId"].as_u64()?),
            Groups => Members(r["GroupCategoryId"].as_u64()?),
            Checklists => Items(r["Id"].as_u64()?),
            Rubrics => Rubric(r["Id"].as_u64()?),
            _ => return None,
        })
    }
}

#[derive(Default)]
pub struct Panel {
    generation: u64,
    confirm_join: Option<u64>,
    editor: quizzes::Editor,
    trail: Vec<Tool>,
    rows: Vec<Value>,
    busy: bool,
    error: Option<String>,
    reply: Option<(u64, String)>,
    edit: TextEdit,
}
pub struct Update {
    generation: u64,
    result: Result<Vec<Value>, String>,
    sent: bool,
}
impl Panel {
    pub fn reset(&mut self) {
        *self = Self {
            generation: self.generation + 1,
            ..Default::default()
        }
    }
    pub fn finish(&mut self, u: Update) {
        if self.generation != u.generation {
            return;
        }
        self.busy = false;
        if u.sent {
            self.editor = Default::default();
            self.reply = None;
            self.edit.clear();
            self.rows.clear()
        }
        match u.result {
            Ok(rows) => self.rows = rows,
            Err(e) => self.error = Some(e),
        }
    }
}
fn rich(v: &Value) -> String {
    v["Text"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| strip_html_plain(v["Html"].as_str().or(v.as_str()).unwrap_or("")))
}
impl RustZone {
    fn join_group(&mut self, category: u64, group: u64) {
        let (Some(client), Some(course)) =
            (self.client.clone(), self.course.as_ref().map(|c| c.id))
        else {
            return;
        };
        let panel = &mut self.course_tools;
        if panel.busy
            || panel.confirm_join != Some(group)
            || panel.trail.last() != Some(&Members(category))
        {
            return;
        }
        panel.busy = true;
        panel.error = None;
        panel.confirm_join = None;
        panel.generation += 1;
        let generation = panel.generation;
        self.spawn_bg(move |tx, waker| {
            let mut sent = false;
            let tool = Members(category);
            let result = (|| -> Result<Vec<Value>> {
                let me = client
                    .whoami_user_id()
                    .context("Could not confirm your account")?;
                client.author_json(
                    course,
                    "POST",
                    &format!("{}{group}/enrollments/", tool.path(&client, course)),
                    json!({"UserId":me}),
                )?;
                sent = true;
                tool.load(&client, course)
                    .context("Enrolled. Reopen Groups to refresh membership.")
            })()
            .map_err(|e| format!("{e:#}"));
            let _ = tx.send_blocking(AppMsg::Tool(Update {
                generation,
                result,
                sent,
            }));
            if let Some(w) = waker {
                w()
            }
        });
    }

    fn load_tool(&mut self, next: Option<Tool>, send: bool) {
        let (Some(client), Some(c)) = (self.client.clone(), self.course.as_ref().map(|c| c.id))
        else {
            self.push_toast("Sign in to open course tools");
            return;
        };
        let panel = &mut self.course_tools;
        if panel.busy {
            return;
        }
        if !send {
            if let Some(tool) = next {
                panel.trail.push(tool)
            } else {
                panel.trail.pop();
            }
            panel.editor = Default::default();
            panel.confirm_join = None;
            panel.rows.clear();
            panel.reply = None;
            panel.edit.clear();
        }
        panel.error = None;
        let Some(tool) = panel.trail.last().copied() else {
            return;
        };
        let reply = if send {
            let Some((id, subject)) = panel.reply.clone() else {
                return;
            };
            let body = panel.edit.text.trim();
            if body.is_empty() {
                panel.error = Some("Enter a reply first.".into());
                return;
            }
            Some(
                json!({"ParentPostId":id,"Subject":subject,"Message":{"Content":body,"Type":"Text"},"IsAnonymous":false}),
            )
        } else {
            None
        };
        panel.busy = true;
        panel.generation += 1;
        let generation = panel.generation;
        self.spawn_bg(move |tx, waker| {
            let mut sent = false;
            let result = (|| -> Result<Vec<Value>> {
                if let Some(body) = reply {
                    client.author_json(c, "POST", &tool.path(&client, c), body)?;
                    sent = true;
                }
                tool.load(&client, c).with_context(|| {
                    if sent {
                        "Reply posted. Reload the topic to see it."
                    } else {
                        "Could not read this course tool."
                    }
                })
            })()
            .map_err(|e| format!("{e:#}"));
            let _ = tx.send_blocking(AppMsg::Tool(Update {
                generation,
                result,
                sent,
            }));
            if let Some(w) = waker {
                w()
            }
        });
    }
    pub fn tool_back(&mut self) -> bool {
        if self.course_tools.trail.is_empty() {
            return false;
        }
        if self.course_tools.busy {
            self.course_tools.reset()
        } else {
            self.load_tool(None, false)
        }
        true
    }

    pub fn tool_view(&self, mobile: bool, width: f32, height: f32) -> El {
        let panel = &self.course_tools;
        let mut content = col()
            .w_full()
            .gap(18.)
            .pt(if mobile { 12. } else { 28. })
            .pb(158.);
        let p = palette();
        let heading = |name: &str| {
            text(name.to_owned())
                .font(font_ui(21., 650.))
                .color(rgb(p.foreground))
        };
        if let Some(&tool) = panel.trail.last() {
            let title = match tool {
                Updates => "Updates",
                QuizList => "Quizzes",
                QuizMenu(_) => "Quiz tools",
                Questions(_) => "Questions",
                Access(_) => "Special access",
                Attempts(_) => "Quiz attempts",
                Gradebook => "Gradebook",
                Grades(_) => "Class grades",
                Forums => "Discussions",
                Topics(_) => "Topics",
                Posts(..) => "Threads",
                Thread(..) => "Discussion",
                Groups => "Groups",
                Members(_) => "Group members",
                Checklists => "Checklists",
                Items(_) => "Checklist items",
                Surveys => "Surveys",
                Rubrics => "Rubrics",
                Rubric(_) => "Rubric criteria",
            };
            content = content
                .child(
                    row()
                        .items_center()
                        .gap(10.)
                        .child(icon_button("tool/back", "back", "Back").on_press(
                            |s: &mut RustZone| {
                                s.tool_back();
                            },
                        ))
                        .child(heading(title)),
                )
                .child(self.tool_results(tool, width - 56.));
        } else {
            let teaching = self
                .course
                .as_ref()
                .is_some_and(|c| self.has_teaching_access(c.id));
            let mut tiles = vec![
                ("Discussions", "discussion", p.accent, Forums),
                ("Updates", "bell", p.blue, Updates),
                ("Groups", "people", p.purple, Groups),
                ("Checklists", "clipboard-check", p.green, Checklists),
                ("Surveys", "clipboard", p.red, Surveys),
                ("Rubrics", "grade", p.yellow, Rubrics),
            ];
            if teaching {
                tiles.extend([
                    ("Gradebook", "book", p.blue, Gradebook),
                    ("Quizzes", "grid", p.accent, QuizList),
                ]);
            }
            let columns = if width < 620. || height > width * 1.3 {
                2
            } else if teaching {
                4
            } else {
                3
            };
            let pad = if mobile { 12. } else { 22. };
            let gap = if mobile { 10. } else { 16. };
            let mut grid = col()
                .key("scroll/tools")
                .w_full()
                .grow(1.)
                .min_h(0.)
                .scroll(scroll_spec())
                .gap(gap)
                .px(pad)
                .pt(pad)
                .pb(if teaching && width < 660. { 150. } else { 100. });
            for group in tiles.chunks(columns) {
                let mut line = row().w_full().grow(1.).h(0.).min_h(108.).gap(gap);
                for &(name, glyph, color, target) in group {
                    let key = match target {
                        Gradebook => "gradebook",
                        QuizList => "manage-quizzes",
                        Updates => "Course updates",
                        _ => name,
                    };
                    let size = if mobile || height < 600. { 48. } else { 76. };
                    line = line.child(motion::interactive(
                        col()
                            .key(format!("tool/{key}"))
                            .role("button")
                            .label(name)
                            .w(0.)
                            .min_w(0.)
                            .grow(1.)
                            .h_full()
                            .center()
                            .gap(if mobile { 10. } else { 18. })
                            .radius(if mobile { 16. } else { 22. })
                            .continuous_corners()
                            .cursor(Cursor::Pointer)
                            .fill(tint(color, 0x09))
                            .border(1., tint(color, 0x27))
                            .hover_fill(tint(color, 0x18))
                            .press_fill(tint(color, 0x24))
                            .motion(motion::snappy())
                            .child(
                                el().size(size, size)
                                    .radius(size * 0.33)
                                    .continuous_corners()
                                    .center()
                                    .fill(tint(color, 0x19))
                                    .child(icon(glyph, size * 0.52, rgb(color))),
                            )
                            .child(
                                text(name)
                                    .font(font_ui(if mobile { 14. } else { 18. }, 600.))
                                    .color(rgb(p.foreground)),
                            )
                            .on_press(move |s: &mut RustZone| s.load_tool(Some(target), false)),
                    ));
                }
                grid = grid.child(line);
            }
            return grid;
        }
        col()
            .key(format!("scroll/tools/{:?}", panel.trail.last()))
            .w_full()
            .grow(1.)
            .min_h(0.)
            .scroll(scroll_spec())
            .child(
                col()
                    .w_full()
                    .items_center()
                    .px(if mobile { 14. } else { 28. })
                    .child(content),
            )
    }
    fn tool_results(&self, tool: Tool, width: f32) -> El {
        let panel = &self.course_tools;
        let p = palette();
        let mut view = col().w_full().gap(12.);
        if panel.busy {
            return view.child(loading_state("spinner/tools", "Loading…"));
        }
        if let Some(e) = &panel.error {
            view = view.child(caption(e).wrap())
        } else if panel.rows.is_empty() {
            view = view.child(
                col()
                    .w_full()
                    .py(48.)
                    .center()
                    .gap(10.)
                    .child(icon("folder_open", 24., rgb(p.muted)))
                    .child(caption("No visible items")),
            )
        }
        if matches!(tool, QuizMenu(_) | Questions(_) | Access(_) | Attempts(_)) {
            return view.child(self.quiz_tools(tool));
        }
        if let Grades(id) = tool {
            if !panel.rows.is_empty() {
                view = view.child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(caption(format!("{} learners", panel.rows.len())))
                        .child(button("grades/export", "Export CSV").on_press(
                            move |s: &mut RustZone| {
                                if let Some(c) = &s.course {
                                    let course = c.id;
                                    let rows = s.course_tools.rows.clone();
                                    s.bulk_result(
                                        move || {
                                            crate::gradebook::export(course, id, &rows)
                                                .unwrap_or_else(|e| e.to_string())
                                        },
                                        |s, message| s.push_toast(message),
                                    );
                                }
                            },
                        )),
                );
            }
            for grade in &panel.rows {
                let [id, name, value] = crate::gradebook::cells(grade);
                view = view
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .gap(12.)
                            .child(
                                col()
                                    .grow(1.)
                                    .min_w(0.)
                                    .child(
                                        text(name)
                                            .font(font_ui(14., 500.))
                                            .color(rgb(p.foreground))
                                            .wrap(),
                                    )
                                    .child(caption(id)),
                            )
                            .child(caption(if value.is_empty() {
                                "Ungraded".into()
                            } else {
                                value
                            })),
                    )
                    .child(el().w_full().h(1.).fill(divider_subtle()));
            }
            return view;
        }
        for (i, r) in panel.rows.iter().enumerate() {
            if matches!(tool, Rubric(_)) {
                let report = crate::rubric::Report::build(r, &Value::Null);
                view = view.child(crate::rubric::report_view(&report, width, i, None));
                continue;
            }
            let title = r["Name"]
                .as_str()
                .or(r["Subject"].as_str())
                .unwrap_or("Untitled");
            if let Some(child) = tool.child(r) {
                let glyph = match child {
                    Grades(_) => "grade",
                    Topics(_) | Posts(..) | Thread(..) => "discussion",
                    Members(_) => "people",
                    Items(_) => "clipboard-check",
                    _ => "grade",
                };
                view = view.child(
                    col()
                        .w_full()
                        .radius(r_lg())
                        .clip_rounded(r_lg())
                        .fill(rgb(p.panel))
                        .border(1., divider_subtle())
                        .child(tool_row(
                            format!("tool/item/{i}"),
                            glyph,
                            title,
                            &if matches!(child, Thread(..)) {
                                let count = r["PostCount"].as_u64().unwrap_or(1);
                                format!(
                                    "{}, {count} {}",
                                    r["PostingUserDisplayName"].as_str().unwrap_or("Anonymous"),
                                    if count == 1 { "post" } else { "posts" }
                                )
                            } else if matches!(
                                child,
                                Grades(_) | Rubric(_) | Items(_) | Members(_) | QuizMenu(_)
                            ) {
                                String::new()
                            } else {
                                rich(&r["Description"])
                            },
                            child,
                        )),
                );
                continue;
            }
            let body = match tool {
                Thread(..) => format!(
                    "{}, {}\n{}",
                    r["PostingUserDisplayName"].as_str().unwrap_or("Anonymous"),
                    r["DatePosted"]
                        .as_str()
                        .map(crate::api::format_iso_short)
                        .unwrap_or_default(),
                    rich(&r["Message"])
                ),
                Members(_) => r["Members"].as_str().unwrap_or("").into(),
                Items(_) => {
                    let due = r["DueDate"]
                        .as_str()
                        .filter(|due| !due.trim().is_empty())
                        .map(|due| format!("Due {}", crate::api::format_iso_short(due)));
                    let about = Some(rich(&r["Description"])).filter(|s| !s.trim().is_empty());
                    let lines: Vec<_> = due.into_iter().chain(about).collect();
                    lines.join("\n")
                }
                _ => rich(&r["Description"]),
            };
            let mut card = col()
                .w_full()
                .padding(16.0)
                .gap(10.)
                .radius(r_lg())
                .continuous_corners()
                .fill(rgb(p.panel))
                .border(1., divider_subtle())
                .child(
                    text(title.to_owned())
                        .font(font_ui(15., 600.))
                        .color(rgb(p.foreground))
                        .wrap(),
                )
                .child(
                    text(body)
                        .font(font_ui(14., 400.))
                        .color(rgb(p.foreground))
                        .wrap(),
                );
            if let Members(category) = tool
                && let Some(group) = r["GroupId"].as_u64()
            {
                if r["Joined"] == true {
                    card = card.child(caption("Your group"))
                } else if r["CanJoin"] == true {
                    let confirm = panel.confirm_join == Some(group);
                    let mut actions = row().gap(8.).child(
                        button(
                            format!("join/{group}"),
                            if confirm {
                                "Confirm enrolment"
                            } else {
                                "Join group"
                            },
                        )
                        .on_press(move |s: &mut RustZone| {
                            if confirm {
                                s.join_group(category, group)
                            } else {
                                s.course_tools.confirm_join = Some(group)
                            }
                        }),
                    );
                    if confirm {
                        actions = actions.child(
                            button("join/cancel", "Cancel")
                                .on_press(|s: &mut RustZone| s.course_tools.confirm_join = None),
                        )
                    }
                    card = card.child(actions)
                }
            }
            if matches!(tool, Thread(..))
                && let Some(id) = r["PostId"].as_u64()
            {
                if panel.reply.as_ref().is_some_and(|a| a.0 == id) {
                    card = card
                        .child(
                            text_input(&panel.edit, font_ui(14., 400.))
                                .key("discussion/reply")
                                .label("Reply")
                                .color(rgb(p.foreground))
                                .w_full()
                                .placeholder("Type a reply…", rgb(p.muted))
                                .on_edit(|s: &mut RustZone| &mut s.course_tools.edit),
                        )
                        .child(
                            button_accent("discussion/send", "Post reply")
                                .on_press(|s: &mut RustZone| s.load_tool(None, true)),
                        )
                        .child(button("discussion/cancel", "Cancel").on_press(
                            |s: &mut RustZone| {
                                s.course_tools.reply = None;
                                s.course_tools.edit.clear()
                            },
                        ));
                } else if panel.reply.is_none() {
                    let subject = title.to_owned();
                    card = card.child(row().child(
                        button(format!("discussion/reply/{id}"), "Reply").on_press(
                            move |s: &mut RustZone| {
                                s.course_tools.reply = Some((id, subject.clone()))
                            },
                        ),
                    ));
                }
            }
            view = view.child(card);
        }
        view
    }
}

fn tool_row(key: String, glyph: &str, name: &str, detail: &str, target: Tool) -> El {
    let p = palette();
    let mut labels = col().grow(1.).min_w(0.).gap(3.).child(
        text(name.to_owned())
            .font(font_ui(15., 600.))
            .color(rgb(p.foreground))
            .wrap(),
    );
    if !detail.is_empty() {
        labels = labels.child(
            text(detail.to_owned())
                .font(font_ui(12.5, 400.))
                .color(rgb(p.muted))
                .truncate(),
        )
    }
    motion::interactive(
        row()
            .key(key)
            .role("button")
            .w_full()
            .items_center()
            .gap(13.)
            .px(16.)
            .py(14.)
            .cursor(Cursor::Pointer)
            .hover_fill(rgb(p.raised))
            .motion(motion::snappy())
            .child(
                el().size(36., 36.)
                    .radius(r_sm())
                    .continuous_corners()
                    .fill(tint(p.accent, 0x19))
                    .center()
                    .child(icon(glyph, 18., rgb(p.accent))),
            )
            .child(labels)
            .child(icon("chevron", 15., rgb(p.muted)))
            .on_press(move |s: &mut RustZone| s.load_tool(Some(target), false)),
    )
}

#[test]
fn rubric_routes_require_the_assignment_id() {
    let client = Client::test_with_teaching_courses(&[]);
    let detail = Rubrics.child(&json!({"Id":51})).unwrap();
    assert!(
        detail
            .path(&client, 4)
            .ends_with("/4/rubrics/?objectType=Dropbox&objectId=51")
    );
}
