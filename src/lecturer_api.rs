//! Brightspace authoring contracts: https://docs.valence.desire2learn.com/res/
use crate::{
    api::{BASE, Client},
    lecturer::{Draft, Kind, Question},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

#[derive(Clone, Debug)]
pub struct Published {
    pub id: u64,
    pub url: String,
    pub complete: bool,
    pub message: String,
}

fn rich(text: &str) -> Value {
    json!({"Content": text, "Type": "Text"})
}
fn id(value: &Value, field: &str) -> Result<u64> {
    value[field].as_u64().or_else(|| value[field].as_str()?.parse().ok())
        .context("LearningZone accepted the request but returned no item ID. Check the course before trying again.")
}

pub fn due_date(text: &str) -> Result<Option<String>> {
    if text.is_empty() {
        return Ok(None);
    }
    let b = text.as_bytes();
    ensure!(
        b.len() == 20
            && b[4] == b'-'
            && b[7] == b'-'
            && b[10] == b'T'
            && b[13] == b':'
            && b[16] == b':'
            && b[19] == b'Z'
            && b.iter()
                .enumerate()
                .all(|(i, c)| matches!(i, 4 | 7 | 10 | 13 | 16 | 19) || c.is_ascii_digit()),
        "Use a UTC due date like 2026-12-18T17:00:00Z, or leave it blank."
    );
    let year: u32 = text[0..4].parse()?;
    let month: u32 = text[5..7].parse()?;
    let day: u32 = text[8..10].parse()?;
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        2 => {
            if leap {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => 0,
    };
    ensure!(
        year > 0
            && day > 0
            && day <= days
            && text[11..13].parse::<u32>()? < 24
            && text[14..16].parse::<u32>()? < 60
            && text[17..19].parse::<u32>()? < 60,
        "The due date is not a valid UTC date and time."
    );
    Ok(Some(text.into()))
}

pub fn validate(d: &Draft) -> Result<()> {
    ensure!(!d.title.trim().is_empty(), "Give the item a title.");
    ensure!(
        matches!(d.kind, Kind::Quiz | Kind::Module) || !d.body.trim().is_empty(),
        "Add content or instructions before publishing."
    );
    if matches!(d.kind, Kind::Assignment | Kind::Quiz) {
        due_date(&d.due)?;
        assessment_settings(d)?;
        if !d.points.is_empty() {
            ensure!(
                d.points
                    .parse::<f64>()
                    .is_ok_and(|p| p.is_finite() && p > 0.0),
                "Points must be a positive number."
            );
        }
    }
    if d.kind == Kind::Lesson {
        ensure!(d.module_id.is_some(), "Select the module for this lesson.");
    }
    if d.kind == Kind::Quiz {
        ensure!(!d.questions.is_empty(), "Add at least one quiz question.");
        for q in &d.questions {
            validate_question(q)?;
        }
    }
    ensure!(
        d.remote_id.is_none(),
        "This item already exists in LearningZone. Open it there to manage it."
    );
    Ok(())
}

pub fn validate_question(q: &Question) -> Result<()> {
    crate::author_quiz::validate(q)
}
fn question_payload(q: &Question) -> Value {
    crate::author_quiz::payload(q)
}

pub(crate) fn grade_item(text: &str) -> Result<Option<u64>> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    text.trim()
        .parse::<u64>()
        .ok()
        .filter(|id| *id > 0)
        .map(Some)
        .context("Enter a positive gradebook item ID.")
}

pub(crate) fn check_window(start: &str, end: &str) -> Result<()> {
    if !start.is_empty() && !end.is_empty() {
        ensure!(
            crate::api::parse_iso_unix(start) < crate::api::parse_iso_unix(end),
            "Availability must end after it starts."
        );
    }
    Ok(())
}

fn assessment_settings(d: &Draft) -> Result<(Option<String>, Option<String>, Option<u64>)> {
    let field = |key: &str| d.quiz.fields.get(key).map(|s| s.trim()).unwrap_or_default();
    let start = due_date(field("start")).context("Invalid availability start date")?;
    let end = due_date(field("end")).context("Invalid availability end date")?;
    check_window(field("start"), field("end"))?;
    Ok((start, end, grade_item(field("grade_item"))?))
}

fn assignment_payload(d: &Draft) -> Result<Value> {
    let (start, end, grade) = assessment_settings(d)?;
    let availability =
        (start.is_some() || end.is_some()).then(|| json!({"StartDate":start,"EndDate":end}));
    let due = due_date(&d.due)?;
    Ok(
        json!({"CategoryId": null, "Name": d.title, "CustomInstructions": rich(&d.body),
        "Availability": availability, "GroupTypeId": null, "DueDate": due, "DisplayInCalendar": due.is_some(),
        "NotificationEmail": null, "IsHidden": d.hidden,
        "Assessment": {"ScoreDenominator": if d.points.is_empty() { None } else { Some(d.points.parse::<f64>()?) }},
        "IsAnonymous": false, "DropboxType": null, "SubmissionType": null, "CompletionType": null, "SubmissionRule": null,
        "GradeItemId": grade, "AllowOnlyUsersWithSpecialAccess": false}),
    )
}

fn quiz_payload(d: &Draft, active: bool) -> Result<Value> {
    let due = due_date(&d.due)?;
    let (start, end, grade) = assessment_settings(d)?;
    let (attempts, minutes) = crate::author_quiz::saved_settings(&d.quiz)?;
    Ok(json!({"Name": d.title, "IsActive": active, "SortOrder": 0,
        "AutoExportToGrades": false, "GradeItemId": grade, "IsAutoSetGraded": false,
        "Instructions": {"Text": rich(&d.body), "IsDisplayed": true},
        "Description": {"Text": rich(""), "IsDisplayed": false},
        "StartDate": start, "EndDate": end, "DueDate": due, "DisplayInCalendar": due.is_some(),
        "NumberOfAttemptsAllowed": attempts, "LateSubmissionInfo": {"LateSubmissionOption": 0, "LateLimitMinutes": null},
        "SubmissionTimeLimit": {"IsEnforced": minutes.is_some(), "ShowClock": minutes.is_some(), "TimeLimitValue": minutes.unwrap_or(0)},
        "SubmissionGracePeriod": null, "Password": null,
        "Header": {"Text": rich(""), "IsDisplayed": false}, "Footer": {"Text": rich(""), "IsDisplayed": false},
        "AllowHints": d.questions.iter().any(|q| !q.hint.trim().is_empty()), "DisableRightClick": false, "DisablePagerAndAlerts": false,
        "NotificationEmail": null, "CalcTypeId": 1, "RestrictIPAddressRange": null, "CategoryId": null,
        "PreventMovingBackwards": false, "Shuffle": d.quiz.shuffle, "AllowOnlyUsersWithSpecialAccess": false,
        "IsRetakeIncorrectOnly": false, "PagingTypeId": 0, "IsSynchronous": false, "DeductionPercentage": null,
        "HideQuestionPoints": false, "IsSingleSession": false, "AnnotationToolsEnabled": false}))
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

impl Client {
    /// Streaming PUT for large multipart lesson replacements (avoids buffering 128 MiB in RAM
    /// and disables the 45s global timeout so slower uplinks don't abort mid-upload).
    pub(crate) fn author_put_stream(
        &self,
        course: u64,
        path: &str,
        content_type: &str,
        reader: &mut dyn std::io::Read,
    ) -> Result<()> {
        let token = self.oauth_token()?;
        let csrf = self.csrf_token()?;
        self.wait_for_rate_limit()?;
        let url = format!("{BASE}{path}");
        let response = self
            .agent
            .put(&url)
            .header("Authorization", &format!("Bearer {token}"))
            .header("Cookie", &self.cookie)
            .header("X-Csrf-Token", csrf.as_str())
            .header("Origin", crate::instance::origin())
            .header("Referer", &format!("{BASE}/d2l/home/{course}"))
            .header("Content-Type", content_type)
            .config()
            .timeout_global(None)
            .timeout_per_read(Some(std::time::Duration::from_secs(30)))
            .timeout_per_write(Some(std::time::Duration::from_secs(30)))
            .timeout_recv_response(Some(std::time::Duration::from_secs(60)))
            .build()
            .send(ureq::SendBody::from_reader(reader))
            .context("Upload connection failed. Check LearningZone before retrying.")?;
        if matches!(response.status().as_u16(), 401 | 403) {
            self.invalidate_oauth_token(&token);
        }
        self.check_session_status(response.status().as_u16(), &csrf);
        let status = response.status().as_u16();
        crate::api::drain(response);
        match status {
            200..=299 => Ok(()),
            401 | 302 | 303 => {
                bail!("Your LearningZone session expired. Sign in again before publishing.")
            }
            403 => bail!("You do not have permission to modify this course."),
            _ => bail!("Upload failed (HTTP {status})."),
        }
    }

    // Mutations are never retried automatically: a timeout can occur after the
    // server commits. Redirects are disabled by the shared agent configuration.
    pub(crate) fn author_request(
        &self,
        course: u64,
        method: &str,
        path: &str,
        content_type: &str,
        body: Vec<u8>,
    ) -> Result<Value> {
        let token = self.oauth_token()?;
        let csrf = self.csrf_token()?;
        self.wait_for_rate_limit()?;
        let url = format!("{BASE}{path}");
        let builder = match method {
            "PUT" => self.agent.put(&url),
            "POST" => self.agent.post(&url),
            "DELETE" => self.agent.delete(&url).force_send_body(),
            _ => bail!("Unsupported authoring method"),
        };
        let mut response = builder.header("Authorization", &format!("Bearer {token}"))
            .header("Cookie", &self.cookie).header("X-Csrf-Token", csrf.as_str())
            .header("Origin", crate::instance::origin()).header("Referer", &format!("{BASE}/d2l/home/{course}"))
            .header("Content-Type", content_type).send(body.as_slice())
            .context("Publishing connection failed. Check LearningZone before retrying; the server may have created the item.")?;
        if matches!(response.status().as_u16(), 401 | 403) {
            self.invalidate_oauth_token(&token);
        }
        self.check_session_status(response.status().as_u16(), &csrf);
        if response.status().is_success() && path.contains("/quizzes") {
            self.invalidate_quizzes(course);
        }
        match response.status().as_u16() {
            200..=299 => {
                let body = response.body_mut().read_to_string().context("LearningZone accepted the request but its response could not be read. Check the course before retrying.")?;
                if body.trim().is_empty() {
                    Ok(Value::Null)
                } else {
                    serde_json::from_str(&body).context("LearningZone accepted the request but returned an unexpected response. Check the course before retrying.")
                }
            }
            401 | 302 | 303 => {
                crate::api::drain(response);
                bail!("Your LearningZone session expired. Sign in again before publishing.")
            }
            403 => {
                crate::api::drain(response);
                bail!(
                    "LearningZone denied publishing permission for this course (HTTP 403). Your account's course permissions must allow this action."
                )
            }
            404 | 405 => {
                let status = response.status();
                crate::api::drain(response);
                bail!(
                    "This authoring endpoint is unavailable on LearningZone (HTTP {}).",
                    status
                )
            }
            code => {
                let detail = response
                    .body_mut()
                    .read_json::<Value>()
                    .ok()
                    .and_then(|v| {
                        v["Message"]
                            .as_str()
                            .or(v["message"].as_str())
                            .map(str::to_owned)
                    })
                    .unwrap_or_default();
                bail!("LearningZone could not publish the item (HTTP {code}). {detail}")
            }
        }
    }

    pub(crate) fn author_json(
        &self,
        course: u64,
        method: &str,
        path: &str,
        body: Value,
    ) -> Result<Value> {
        self.author_request(
            course,
            method,
            path,
            "application/json",
            serde_json::to_vec(&body)?,
        )
    }

    pub(crate) fn publish_teaching_item_base(&self, course: u64, d: &Draft) -> Result<Published> {
        ensure!(
            self.is_lecturer(course),
            "No teaching role was detected for this course. Refresh your course enrollments."
        );
        validate(d)?;
        let root = format!("/d2l/api/le/{}/{course}", self.le);
        let (item_id, url) = match d.kind {
            Kind::Announcement => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_secs();
                // Reuse the calendar formatter's UTC conversion for the publication timestamp.
                let date = crate::api::utc_iso(now as i64);
                let created = self.author_json(
                    course,
                    "POST",
                    &format!("{root}/news/"),
                    json!({
                    "Title": d.title, "Body": {"Text": d.body, "Html": null}, "StartDate": date,
                    "EndDate": null, "IsGlobal": false, "IsPublished": !d.hidden,
                    "ShowOnlyInCourseOfferings": false, "IsAuthorInfoShown": true,
                    "IsPinned": false, "IsStartDateShown": true, "SortOrder": null}),
                )?;
                let item_id = id(&created, "Id")?;
                (item_id, format!("/d2l/le/news/{course}/{item_id}/view"))
            }
            Kind::Assignment => {
                let created = self.author_json(
                    course,
                    "POST",
                    &format!("{root}/dropbox/folders/"),
                    assignment_payload(d)?,
                )?;
                let item_id = id(&created, "Id")?;
                (
                    item_id,
                    format!("/d2l/lms/dropbox/admin/folders_manage.d2l?ou={course}"),
                )
            }
            Kind::Module => {
                let destination = match d.module_id {
                    Some(parent) => format!("{root}/content/modules/{parent}/structure/"),
                    None => format!("{root}/content/root/"),
                };
                let created = self.author_json(course, "POST", &destination, json!({
                    "Title": d.title, "ShortTitle": "", "Type": 0, "ModuleStartDate": null,
                    "ModuleEndDate": null, "ModuleDueDate": null, "IsHidden": d.hidden, "IsLocked": false,
                    "Description": rich(&d.body)}))?;
                (
                    id(&created, "Id")?,
                    format!("/d2l/le/content/{course}/Home"),
                )
            }
            Kind::Lesson => {
                let info: Value =
                    self.json(&format!("/d2l/api/lp/{}/courses/{course}", self.lp))?;
                let path = info["Path"]
                    .as_str()
                    .context("LearningZone did not provide the course content folder")?;
                let nonce = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_nanos();
                let filename = format!("rustzone-lesson-{nonce}.html");
                let file_path = format!("{}/{filename}", path.trim_end_matches('/'));
                let metadata = json!({"Title": d.title, "ShortTitle": "", "Type": 1, "TopicType": 1,
                    "Url": file_path, "StartDate": null, "EndDate": null, "DueDate": null,
                    "IsHidden": d.hidden, "IsLocked": false, "OpenAsExternalResource": null,
                    "Description": null, "MajorUpdate": null, "MajorUpdateText": null, "ResetCompletionTracking": null});
                let html = format!(
                    "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>{}</title><body><h1>{}</h1><div style=\"white-space:pre-wrap\">{}</div></body></html>",
                    html_escape(&d.title),
                    html_escape(&d.title),
                    html_escape(&d.body)
                );
                let boundary = format!("RustZoneLesson{nonce}");
                let body = format!(
                    "--{boundary}\r\nContent-Type: application/json\r\n\r\n{metadata}\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"\"; filename=\"{filename}\"\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}\r\n--{boundary}--\r\n"
                );
                let created = self.author_request(
                    course,
                    "POST",
                    &format!(
                        "{root}/content/modules/{}/structure/?renameFileIfExists=true",
                        d.module_id.unwrap()
                    ),
                    &format!("multipart/mixed; boundary={boundary}"),
                    body.into_bytes(),
                )?;
                let item_id = id(&created, "Id")?;
                (
                    item_id,
                    format!("/d2l/le/content/{course}/viewContent/{item_id}/View"),
                )
            }
            Kind::Quiz => {
                let version: Vec<u32> = self.le.split('.').filter_map(|s| s.parse().ok()).collect();
                ensure!(
                    version.as_slice() >= [1, 100].as_slice(),
                    "LearningZone must support LE API 1.100 or later to create quiz questions. No quiz has been created."
                );
                return publish_quiz_with(course, &root, d, |method, path, payload| {
                    self.author_json(course, method, path, payload)
                });
            }
        };
        Ok(Published {
            id: item_id,
            url,
            complete: true,
            message: format!(
                "{} {} to LearningZone (ID {item_id}).",
                d.kind.label(),
                if d.hidden {
                    "saved hidden"
                } else {
                    "published"
                }
            ),
        })
    }
}

fn publish_quiz_with(
    course: u64,
    root: &str,
    d: &Draft,
    mut write: impl FnMut(&str, &str, Value) -> Result<Value>,
) -> Result<Published> {
    let created = write("POST", &format!("{root}/quizzes/"), quiz_payload(d, false)?)?;
    let item_id = id(&created, "QuizId")?;
    let url = format!("/d2l/lms/quizzing/admin/quizzes_manage.d2l?ou={course}");
    let finish = (|| -> Result<()> {
        for q in &d.questions {
            write(
                "POST",
                &format!("{root}/quizzes/{item_id}/questions/"),
                question_payload(q),
            )?;
        }
        write(
            "PUT",
            &format!("{root}/quizzes/{item_id}"),
            quiz_payload(d, true)?,
        )?;
        Ok(())
    })();
    match finish {
        Ok(()) => Ok(Published {
            id: item_id,
            url,
            complete: true,
            message: format!("Quiz published to LearningZone (ID {item_id})."),
        }),
        Err(error) => Ok(Published {
            id: item_id,
            url,
            complete: false,
            message: format!(
                "Quiz {item_id} was created, but publishing did not finish: {error}. Open it in LearningZone to review its questions and visibility before making changes."
            ),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quiz() -> Draft {
        Draft {
            resources: Vec::new(),
            hidden: false,
            kind: Kind::Quiz,
            title: "Review".into(),
            body: "Choose one answer.".into(),
            due: String::new(),
            points: String::new(),
            module_id: None,
            remote_id: None,
            remote_url: None,
            quiz: Default::default(),
            questions: vec![Question {
                text: "2 + 2?".into(),
                answers: vec!["3".into(), "4".into()],
                correct: 1,
                points: 2.0,
                kind: Default::default(),
                info: Value::Null,
                hint: String::new(),
                feedback: String::new(),
                bonus: false,
                mandatory: false,
                editor: None,
            }],
        }
    }

    #[test]
    fn quiz_is_activated_only_after_questions_are_created() {
        let mut requests = Vec::new();
        let result = publish_quiz_with(101, "/api/101", &quiz(), |method, path, payload| {
            requests.push((method.to_owned(), path.to_owned(), payload));
            Ok(json!({"QuizId": 42}))
        })
        .unwrap();
        assert!(result.complete);
        assert_eq!(requests.len(), 3);
        assert_eq!(requests[0].0, "POST");
        assert_eq!(requests[0].2["IsActive"], false);
        assert_eq!(requests[1].1, "/api/101/quizzes/42/questions/");
        assert_eq!(requests[2].0, "PUT");
        assert_eq!(requests[2].2["IsActive"], true);
    }

    #[test]
    fn partial_quiz_failure_preserves_remote_id_and_does_not_activate_or_retry() {
        let mut calls = 0;
        let result = publish_quiz_with(101, "/api/101", &quiz(), |_, _, _| {
            calls += 1;
            if calls == 1 {
                Ok(json!({"QuizId": 42}))
            } else {
                bail!("HTTP 403")
            }
        })
        .unwrap();
        assert_eq!(calls, 2);
        assert!(!result.complete);
        assert_eq!(result.id, 42);
        assert!(result.message.contains("HTTP 403"));
    }

    #[test]
    fn validation_and_role_check_stop_invalid_or_duplicate_publications() {
        let mut d = quiz();
        assert!(validate(&d).is_ok());
        d.remote_id = Some(42);
        assert!(validate(&d).is_err());
        d.remote_id = None;
        let student = Client::test_with_teaching_courses(&[]);
        assert!(
            student
                .publish_teaching_item(101, &d)
                .unwrap_err()
                .to_string()
                .contains("No teaching role")
        );
        let lecturer_other_course = Client::test_with_teaching_courses(&[102]);
        assert!(
            lecturer_other_course
                .publish_teaching_item(101, &d)
                .is_err()
        );
        d.kind = Kind::Assignment;
        d.points = "100".into();
        let payload = assignment_payload(&d).unwrap();
        assert_eq!(payload["IsHidden"], false);
        assert_eq!(payload["DisplayInCalendar"], false);
        assert_eq!(payload["Assessment"]["ScoreDenominator"], 100.0);
        assert_eq!(crate::api::utc_iso(0), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn links_and_windows() {
        let mut d = quiz();
        for (k, v) in [
            ("grade_item", "32"),
            ("start", "2026-10-01T12:00:00Z"),
            ("end", "2026-10-02T12:00:00Z"),
        ] {
            d.quiz.fields.insert(k.into(), v.into());
        }
        assert_eq!(quiz_payload(&d, false).unwrap()["GradeItemId"], 32);
        assert_eq!(
            assignment_payload(&d).unwrap()["Availability"]["StartDate"],
            "2026-10-01T12:00:00Z"
        );
        d.quiz
            .fields
            .insert("end".into(), "2026-09-02T12:00:00Z".into());
        assert!(assignment_payload(&d).is_err());
    }

    #[test]
    fn dates_require_valid_utc_values() {
        assert!(due_date("").unwrap().is_none());
        assert!(due_date("2028-02-29T17:00:00Z").is_ok());
        for date in [
            "Friday",
            "2026-02-29T17:00:00Z",
            "2026-12-18T25:00:00Z",
            "2026-12-18T17:00:00+07:00",
        ] {
            assert!(due_date(date).is_err());
        }
    }
    #[test]
    fn question_key_is_not_embedded_in_student_visible_text() {
        let q = Question {
            text: "2 + 2?".into(),
            answers: vec!["3".into(), "4".into()],
            correct: 1,
            points: 2.0,
            kind: Default::default(),
            info: Value::Null,
            hint: String::new(),
            feedback: String::new(),
            bonus: false,
            mandatory: false,
            editor: None,
        };
        let payload = question_payload(&q);
        assert_eq!(payload["QuestionInfo"]["Answers"][0]["Weight"], 0.0);
        assert_eq!(payload["QuestionInfo"]["Answers"][1]["Weight"], 1.0);
        assert_eq!(payload["QuestionInfo"]["QuestionText"]["Content"], "2 + 2?");
        assert!(validate_question(&Question { correct: 3, ..q }).is_err());
    }
}
