use anyhow::Result;
use serde_json::Value;

pub fn cells(row: &Value) -> [String; 3] {
    let u = &row["User"];
    let grade = &row["GradeValue"];
    let name = u["DisplayName"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| {
            format!(
                "{} {}",
                u["FirstName"].as_str().unwrap_or(""),
                u["LastName"].as_str().unwrap_or("")
            )
        });
    let id = u["Identifier"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| u["Identifier"].as_u64().map(|id| id.to_string()))
        .unwrap_or_default();
    let value = grade["DisplayedGrade"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| grade["PointsNumerator"].as_f64().map(|n| n.to_string()))
        .unwrap_or_default();
    [id, name, value]
}
fn csv_cell(s: &str) -> String {
    let prefix = if s.trim_start().starts_with(['=', '+', '-', '@']) {
        "'"
    } else {
        ""
    };
    format!("\"{prefix}{}\"", s.replace('"', "\"\""))
}
pub fn export(course: u64, item: u64, rows: &[Value]) -> Result<String> {
    let dir = crate::cache::downloads_dir();
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!(
        "grades-{course}-{item}-{}.csv",
        crate::api::now_unix_secs()
    ));
    let mut csv = String::from("User ID,Name,Grade\r\n");
    for row in rows {
        csv.push_str(&cells(row).map(|s| csv_cell(&s)).join(","));
        csv.push_str("\r\n");
    }
    let path = crate::cache::export_file(&path, csv.as_bytes())?;
    Ok(format!("Saved {}", path.display()))
}
#[test]
fn spreadsheet_safe() {
    assert_eq!(csv_cell("=2+2"), "\"'=2+2\"");
    assert_eq!(csv_cell("A,\"B"), "\"A,\"\"B\"");
}
