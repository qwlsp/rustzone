use super::*;
use crate::lecturer_manage::{plain, rich_input};
use anyhow::ensure;

#[derive(Default)]
pub(super) struct Editor {
    target: Option<usize>,
    prompt: TextEdit,
    points: TextEdit,
    confirm: bool,
    user: TextEdit,
    minutes: TextEdit,
}
fn writable(v: &Value) -> Result<Value> {
    match v {
        Value::Object(obj)
            if obj.contains_key("Html") || obj.contains_key("Text") && obj["Text"].is_string() =>
        {
            Ok(rich_input(v))
        }
        Value::Object(obj) => {
            let mut result = json!({});
            for (key, value) in obj {
                if key.ends_with("PartId") {
                    continue;
                }
                result[key] = if key.ends_with("Weight") && value.is_number() {
                    json!(value.as_f64().context("Invalid weight")? / 100.)
                } else {
                    writable(value)?
                };
            }
            Ok(result)
        }
        Value::Array(a) => Ok(Value::Array(a.iter().map(writable).collect::<Result<_>>()?)),
        _ => Ok(v.clone()),
    }
}

fn question_body(q: &Value, prompt: &str, points: &str) -> Result<Value> {
    let score = points.trim().parse::<f64>()?;
    ensure!(score.is_finite() && score > 0., "Enter positive points.");
    let mut body = json!({});
    for key in ["QuestionTypeId", "Name", "Bonus", "Mandatory", "Difficulty"] {
        body[key] = q[key].clone()
    }
    body["Points"] = json!(score);
    body["Hint"] = rich_input(&q["Hint"]);
    body["Feedback"] = rich_input(&q["Feedback"]);
    let mut info = writable(&q["QuestionInfo"])?;
    ensure!(info.is_object(), "Missing question details");
    if q["QuestionTypeId"] != 3 {
        ensure!(!prompt.trim().is_empty(), "Enter the question text.");
        info["QuestionText"] = if plain(&q["QuestionText"]) == prompt {
            rich_input(&q["QuestionText"])
        } else {
            json!({"Content":prompt,"Type":"Text"})
        };
    }
    body["QuestionInfo"] = info;
    Ok(body)
}

impl RustZone {
    fn quiz_change(&mut self, delete: bool) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(course) = self.course.as_ref().map(|c| c.id) else {
            return;
        };
        let panel = &mut self.course_tools;
        let Some(&tool) = panel.trail.last() else {
            return;
        };
        let e = &panel.editor;
        if panel.busy || !client.is_lecturer(course) || delete && !e.confirm {
            return;
        }
        let original = e.target.and_then(|i| panel.rows.get(i)).cloned();
        let prompt = e.prompt.text.clone();
        let points = e.points.text.clone();
        let user = e.user.text.clone();
        let minutes = e.minutes.text.clone();
        panel.busy = true;
        panel.error = None;
        panel.generation += 1;
        let generation = panel.generation;
        self.spawn_bg(move|tx,waker|{
            let mut sent=false;
            let result=(||->Result<Vec<Value>>{
                let (id,body)=match tool{
                    Questions(_)=>{
                        let q=original.context("Select a question")?;
                        let id=q["QuestionId"].as_u64().context("Missing question ID")?;
                        let current:Value=client.json(&format!("{}{id}",tool.path(&client,course)))?;
                        ensure!(current==q,"Question changed. Reload before editing.");
                        (id,if delete{Value::Null}else{question_body(&current,&prompt,&points)?})
                    }
                    Access(_)=>{
                        let id=user.trim().parse::<u64>().context("Enter a learner ID.")?;
                        let latest:Option<Value>=client.json::<Value>(&format!("{}{id}",tool.path(&client,course))).ok().map(|sa|json!({"UserId":id,"SpecialAccess":sa}));
                        let latest_matches = match (&latest, &original) {
                            (Some(a), Some(b)) => a["SpecialAccess"] == b["SpecialAccess"],
                            (None, None) => true,
                            _ => false,
                        };
                        ensure!(latest_matches,"Access changed or already exists. Reload before editing.");
                        let mut data=original.map(|v|v["SpecialAccess"].clone()).unwrap_or_else(||json!({"StartDate":null,"EndDate":null,"DueDate":null,"AttemptsAllowed":null}));
                        if !delete{
                            let minutes=minutes.trim().parse::<u32>().context("Enter a time limit in minutes.")?;
                            ensure!(minutes<=9999,"Maximum time limit is 9999 minutes.");
                            data["SubmissionTimeLimit"]=json!({"IsEnforced":minutes!=0,"TimeLimitValue":minutes});
                        }
                        (id,data)
                    }
                    _=>anyhow::bail!("Invalid quiz action")
                };
                let path=format!("{}{id}",tool.path(&client,course));
                if delete{client.author_request(course,"DELETE",&path,"application/json",vec![])?;}else{client.author_json(course,"PUT",&path,body)?;}
                sent=true;
                tool.load(&client,course).context("Saved. Reopen this tool to refresh.")
            })().map_err(|e|format!("{e:#}"));
            let _=tx.send_blocking(AppMsg::Tool(Update{generation,result,sent}));
            if let Some(w)=waker{w()}
        });
    }
    pub(super) fn quiz_tools(&self, tool: Tool) -> El {
        let panel = &self.course_tools;
        let p = palette();
        let mut view = col().w_full().gap(12.);
        if let QuizMenu(id) = tool {
            for (name, glyph, dest) in [
                ("Questions", "list", Questions(id)),
                ("Attempts", "clipboard-check", Attempts(id)),
                ("Special access", "clock", Access(id)),
            ] {
                view = view.child(tool_row(
                    format!("quiz-admin/{name}"),
                    glyph,
                    name,
                    "",
                    dest,
                ));
            }
            return view;
        }
        let edit = &panel.editor;
        let input = |key: &str, v: &TextEdit, label: &str| {
            text_input(v, font_ui(14., 400.))
                .key(format!("quiz-admin/{key}"))
                .label(label)
                .w_full()
                .color(rgb(p.foreground))
                .placeholder(label, rgb(p.muted))
        };
        if matches!(tool, Access(_)) {
            if edit.target.is_none() {
                view = view.child(
                    input("user", &edit.user, "Learner ID")
                        .single_line()
                        .on_edit(|s: &mut RustZone| &mut s.course_tools.editor.user),
                )
            } else {
                view = view.child(caption(format!("Learner {}", edit.user.text)))
            }
            view = view
                .child(caption("Time limit in minutes · 0 allows unlimited time"))
                .child(
                    input("minutes", &edit.minutes, "Minutes")
                        .single_line()
                        .on_edit(|s: &mut RustZone| &mut s.course_tools.editor.minutes),
                );
        }
        if let Some(q) = edit.target.and_then(|i| panel.rows.get(i))
            && matches!(tool, Questions(_))
        {
            if q["QuestionTypeId"] != 3 {
                view = view.child(caption("Question text")).child(
                    input("prompt", &edit.prompt, "Question")
                        .min_h(64.)
                        .on_edit(|s: &mut RustZone| &mut s.course_tools.editor.prompt),
                )
            }
            view = view.child(caption("Points")).child(
                input("points", &edit.points, "Points")
                    .single_line()
                    .on_edit(|s: &mut RustZone| &mut s.course_tools.editor.points),
            );
        }
        if edit.target.is_some() || matches!(tool, Access(_)) {
            let mut actions = row().flex_wrap().gap(10.).child(
                button_accent("quiz-admin/save", "Save changes")
                    .on_press(|s: &mut RustZone| s.quiz_change(false)),
            );
            if edit.target.is_some() {
                actions = actions
                    .child(
                        button(
                            "quiz-admin/delete",
                            if edit.confirm {
                                "Confirm deletion"
                            } else {
                                "Delete"
                            },
                        )
                        .on_press(|s: &mut RustZone| {
                            if s.course_tools.editor.confirm {
                                s.quiz_change(true)
                            } else {
                                s.course_tools.editor.confirm = true
                            }
                        }),
                    )
                    .child(
                        button("quiz-admin/cancel", "Cancel")
                            .on_press(|s: &mut RustZone| s.course_tools.editor = Editor::default()),
                    );
            }
            view = view.child(actions);
            if edit.target.is_some() {
                return view;
            }
        }
        for (i, v) in panel.rows.iter().enumerate() {
            let label = match tool {
                Questions(_) => format!(
                    "{}. {}  ·  {} points",
                    i + 1,
                    plain(&v["QuestionText"]),
                    v["Points"]
                ),
                Attempts(_) => format!(
                    "Learner {} · Attempt {}\n{}  ·  {}\n{}",
                    v["UserId"],
                    v["AttemptNumber"],
                    v["Completed"].as_str().unwrap_or("In progress"),
                    v["Score"]
                        .as_f64()
                        .map(|n| format!("{n} points"))
                        .unwrap_or_else(|| "Ungraded".into()),
                    plain(&v["AttemptFeedback"])
                ),
                Access(_) => format!(
                    "Learner {} · {}",
                    v["UserId"],
                    v["SpecialAccess"]["SubmissionTimeLimit"]["TimeLimitValue"]
                        .as_u64()
                        .map(|m| format!("{m} minutes"))
                        .unwrap_or_else(|| "Default time limit".into())
                ),
                _ => continue,
            };
            let mut line = row()
                .items_center()
                .gap(10.)
                .w_full()
                .padding(14.)
                .radius(r_sm())
                .fill(rgb(p.panel))
                .child(
                    text(label)
                        .font(font_ui(14., 500.))
                        .color(rgb(p.foreground))
                        .min_w(0.)
                        .grow(1.)
                        .wrap(),
                );
            if let Attempts(quiz) = tool
                && v["Completed"].is_string()
                && let (Some(user), Some(attempt)) =
                    (v["UserId"].as_u64(), v["AttemptNumber"].as_u64())
            {
                line = line.child(
                    icon_button(
                        format!("quiz-admin/grade/{i}"),
                        "edit",
                        "Grade written responses in Brightspace",
                    )
                    .on_press(move |s: &mut RustZone| s.grade_window(quiz, user, attempt)),
                );
            }
            if !matches!(tool, Attempts(_)) {
                line = line.child(
                    icon_button(format!("quiz-admin/edit/{i}"), "edit", "Edit").on_press(
                        move |s: &mut RustZone| {
                            let panel = &mut s.course_tools;
                            let Some(v) = panel.rows.get(i) else { return };
                            panel.editor = Editor {
                                target: Some(i),
                                prompt: TextEdit::new(plain(&v["QuestionText"])),
                                points: TextEdit::new(v["Points"].to_string()),
                                user: TextEdit::new(v["UserId"].to_string()),
                                minutes: TextEdit::new(
                                    v["SpecialAccess"]["SubmissionTimeLimit"]["TimeLimitValue"]
                                        .as_u64()
                                        .map(|m| m.to_string())
                                        .unwrap_or_default(),
                                ),
                                confirm: false,
                            };
                        },
                    ),
                )
            }
            view = view.child(line);
        }
        view
    }
}
#[test]
fn question_write_converts_percentage_weights_and_rich_text() {
    let q = json!({"QuestionTypeId":1,"QuestionText":{"Text":"Prompt","Html":"<b>Prompt</b>"},"QuestionInfo":{"Answers":[{"PartId":1,"Weight":100,"Answer":{"Text":"Yes"}}]}});
    let body = question_body(&q, "Prompt", "4").unwrap();
    assert_eq!(body["QuestionInfo"]["Answers"][0]["Weight"], 1.);
    assert_eq!(body["QuestionInfo"]["QuestionText"]["Type"], "Html");
}
