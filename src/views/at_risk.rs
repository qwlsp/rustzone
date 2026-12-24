//! Students with missing work or low marks, one row each.
use super::lecturer::{header_badge, surface_card};
use crate::{
    CourseTab, RustZone,
    lecturer_manage::ManageTab,
    motion,
    risk::PASS_MARKS,
    theme::palette,
    ui::{caption, divider_subtle, font_ui, icon, icon_button, pill, r_lg, r_pill, rgb, tint},
};
use rune::{Cursor, El, col, el, row, text};

impl RustZone {
    pub(super) fn at_risk_header(&self) -> El {
        let p = palette();
        let mut header = row()
            .key("lecturer/heading")
            .w_full()
            .items_center()
            .gap(10.0)
            .child(header_badge("eye"))
            .child(
                text("At risk")
                    .font(font_ui(18.0, 600.0))
                    .color(rgb(p.foreground)),
            );
        if let Some(report) = &self.lecturer.manage.risk {
            header = header.child(
                pill(
                    format!(
                        "{} of {} students",
                        report.flagged(self.state.pass_mark).len(),
                        report.students.len()
                    ),
                    p.muted,
                )
                .shrink_by(0.0),
            );
        }
        header.child(el().grow(1.0)).child(
            icon_button("lecturer/risk/reload", "refresh", "Check again")
                .on_press(|s: &mut RustZone| s.lecturer_manage_tab(ManageTab::AtRisk)),
        )
    }

    pub(super) fn at_risk_panel(&self) -> El {
        let p = palette();
        let Some(report) = &self.lecturer.manage.risk else {
            return col();
        };
        let pass = self.state.pass_mark;
        let mut marks = row()
            .items_center()
            .gap(6.0)
            .flex_wrap()
            .child(caption("Low mark is below").key("lecturer/risk/pass-label"));
        for mark in PASS_MARKS {
            marks = marks.child(chip(
                format!("lecturer/risk/pass/{mark}"),
                format!("{mark}%"),
                if mark == pass { p.accent } else { p.muted },
                move |s| {
                    s.state.pass_mark = mark;
                    s.state.save();
                },
            ));
        }
        let mut root = col().w_full().gap(12.0).child(marks);
        // An incomplete list must never look like good news.
        if !report.failed.is_empty() {
            root = root.child(
                text(format!(
                    "Could not load {}. This list may be incomplete.",
                    report.failed.join(", ")
                ))
                .key("lecturer/risk/failed")
                .w_full()
                .font(font_ui(12.5, 500.0))
                .color(rgb(p.red))
                .wrap(),
            );
        }
        let rows = report.flagged(pass);
        if rows.is_empty() {
            root = root.child(surface_card(
                "lecturer/risk/empty",
                col()
                    .w_full()
                    .items_center()
                    .py(28.0)
                    .gap(8.0)
                    .child(icon("check", 24.0, rgb(p.muted)))
                    .child(caption(if report.assignments.is_empty() {
                        "No assignments to check yet"
                    } else {
                        "No missing work or low marks found"
                    })),
            ));
        } else {
            let list = col()
                .key("lecturer/risk/list")
                .w_full()
                .radius(r_lg())
                .continuous_corners()
                .fill(rgb(p.panel))
                .border(1.0, divider_subtle());
            root = root.child(self.windowed_rows(
                list,
                "lecturer/risk/list".into(),
                rows,
                78.0,
                |s, _, &i| {
                    let report = s.lecturer.manage.risk.as_ref();
                    let student = report.and_then(|r| r.students.get(i));
                    format!("lecturer/risk/student/{}", student.map_or(0, |s| s.id))
                },
                |s, ix, &i| s.at_risk_row(ix, i),
            ));
        }
        let mut note =
            "Extensions given to individual students are not taken into account.".to_owned();
        if !report.excluded.is_empty() {
            let names: Vec<_> = report
                .excluded
                .iter()
                .map(|(name, why)| format!("{name} ({why})"))
                .collect();
            note.push_str(&format!(" Not included: {}.", names.join(", ")));
        }
        root.child(caption(note).key("lecturer/risk/note").w_full().wrap())
    }

    fn at_risk_row(&self, ix: usize, index: usize) -> El {
        let p = palette();
        let Some(report) = &self.lecturer.manage.risk else {
            return el();
        };
        let Some(student) = report.students.get(index) else {
            return el();
        };
        let mut chips = row().w_full().gap(6.0).flex_wrap().items_center();
        let missing = student.missing.iter().map(|&a| (a, None));
        let low = student
            .low(self.state.pass_mark)
            .map(|(a, mark)| (a, Some(mark)));
        for (assignment, mark) in missing.chain(low) {
            let Some((folder, title)) = report.assignments.get(assignment) else {
                continue;
            };
            let folder = *folder;
            let (label, color) = match mark {
                Some(mark) => (format!("{mark:.0}%: {title}"), p.yellow),
                None => (format!("Missing: {title}"), p.red),
            };
            chips = chips.child(chip(
                format!("lecturer/risk/{}/{folder}", student.id),
                label,
                color,
                move |s| s.open_risk_assignment(folder),
            ));
        }
        let seen = if student.last_access.is_empty() {
            "Never here".to_owned()
        } else {
            let at = super::feeds::format_compact_due(&student.last_access);
            // The day is enough here, and leaves room for the name.
            format!("Last here {}", at.split(',').next().unwrap_or(&at))
        };
        let mut r = col()
            .key(format!("lecturer/risk/student/{}", student.id))
            .w_full()
            .gap(8.0)
            .px(16.0)
            .py(12.0)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(10.0)
                    .child(
                        text(&student.name)
                            .font(font_ui(13.5, 550.0))
                            .color(rgb(p.foreground))
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(caption(seen).shrink_by(0.0)),
            )
            .child(chips);
        if ix > 0 {
            r = r.border_sides([1.0, 0.0, 0.0, 0.0], divider_subtle());
        }
        r
    }

    fn open_risk_assignment(&mut self, folder: u64) {
        if self.lecturer.manage.loading {
            return;
        }
        self.course_tab = CourseTab::Teaching(ManageTab::Marking);
        self.last_teaching_tab = ManageTab::Marking;
        let m = &mut self.lecturer.manage;
        m.tab = ManageTab::Marking;
        m.folder = None;
        m.entries.clear();
        m.selected_entry = None;
        self.load_marking_submissions(folder);
    }
}

fn chip(key: String, label: String, color: u32, press: impl Fn(&mut RustZone) + 'static) -> El {
    motion::interactive(
        el().key(key)
            .role("button")
            .label(&label)
            .focusable(true)
            .max_w(320.0)
            .px(10.0)
            .py(4.0)
            .radius(r_pill())
            .fill(tint(color, 0x20))
            .border(1.0, tint(color, 0x50))
            .cursor(Cursor::Pointer)
            .on_press(press)
            .child(
                text(label)
                    .font(font_ui(12.0, 550.0))
                    .color(rgb(palette().foreground))
                    .truncate(),
            ),
    )
}
