use super::*;
use anyhow::ensure;
use std::io::Read;

const LIMIT: u64 = 512 * 1024 * 1024;
fn safe_component(name: &str) -> bool {
    let base = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    !name.ends_with(['.', ' '])
        && !name.contains(['<', '>', '"', '|', '?', '*'])
        && !name.chars().any(char::is_control)
        && !matches!(
            base.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !["COM", "LPT"].iter().any(|p| {
            base.strip_prefix(p).is_some_and(|v| {
                matches!(
                    v,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        })
}
fn checked_path(path: &Path) -> Result<()> {
    ensure!(
        path.components().count() <= 48
            && !path.as_os_str().is_empty()
            && path
                .components()
                // Windows inserts backslashes between components of enclosed ZIP paths.
                .all(|part| matches!(part, std::path::Component::Normal(name)
                    if safe_component(&name.to_string_lossy()) && !name.to_string_lossy().contains(['\\', ':']))),
        "Unsafe archive path"
    );
    Ok(())
}

fn unpack(file: fs::File, kind: &str, dir: &Path, selected: Option<usize>) -> Result<usize> {
    let mut remaining = LIMIT;
    let mut count = 0;
    let mut save = |name: &Path, input: &mut dyn Read| -> Result<()> {
        checked_path(name)?;
        let target = dir.join(name);
        fs::create_dir_all(target.parent().context("Missing parent")?)?;
        let mut output = fs::File::create_new(target)?;
        let bytes = std::io::copy(&mut input.take(remaining + 1), &mut output)?;
        remaining = remaining
            .checked_sub(bytes)
            .context("Archive exceeds 512 MiB")?;
        count += 1;
        Ok(())
    };
    if kind == "ZIP" {
        let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file))?;
        ensure!(archive.len() <= 10000, "Too many entries");
        for i in 0..archive.len() {
            if selected.is_some_and(|index| index != i) {
                continue;
            }
            let mut entry = archive.by_index(i)?;
            if entry.is_dir() {
                continue;
            }
            ensure!(
                entry.is_file() && !entry.is_symlink(),
                "Links are unsupported"
            );
            let name = entry.enclosed_name().context("Invalid ZIP path")?;
            save(&name, &mut entry)?;
        }
    } else {
        let reader: Box<dyn Read> = if kind == "TAR" {
            Box::new(std::io::BufReader::new(file))
        } else {
            Box::new(flate2::read::GzDecoder::new(std::io::BufReader::new(file)))
        };
        let mut archive = crate::tar::Archive::new(reader.take(LIMIT + 16 * 1024 * 1024));
        let mut i = 0usize;
        while let Some(mut entry) = archive.next_entry()? {
            ensure!(i < 10000, "Too many entries");
            i += 1;
            if entry.is_dir() {
                continue;
            }
            ensure!(entry.is_file(), "Only regular files can be extracted");
            let name = entry.path().to_path_buf();
            save(name.strip_prefix(".").unwrap_or(&name), &mut entry)?;
        }
    }
    Ok(count)
}
fn extract(path: &Path, kind: &str, selected: Option<usize>) -> Result<String> {
    let file = fs::File::open(path)?;
    let root = cache::downloads_dir();
    fs::create_dir_all(&root)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let target = root.join(format!("RustZone-{stamp}"));
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&target)?;
    match unpack(file, kind, &target, selected) {
        Ok(1) => Ok(format!("Extracted 1 file to {}", target.display())),
        Ok(n) => Ok(format!("Extracted {n} files to {}", target.display())),
        Err(e) => {
            let _ = fs::remove_dir_all(&target);
            Err(e)
        }
    }
}
impl crate::RustZone {
    pub fn extract_preview(&self) {
        self.extract_entries(None);
    }
    pub fn extract_entries(&self, selected: Option<usize>) {
        let Some(doc) = &self.doc_preview else { return };
        let Some(path) = doc.local_path.clone() else {
            return;
        };
        let kind = doc.kind.clone();
        self.spawn_bg(move |tx, waker| {
            let msg = extract(&path, &kind, selected)
                .unwrap_or_else(|e| format!("Extraction failed: {e}"));
            let _ = tx.send_blocking(crate::AppMsg::Toast(msg));
            if let Some(w) = waker {
                w()
            }
        });
    }
}
#[test]
fn archive_names_stay_inside_destination() {
    for name in [
        "/etc/a",
        "../x",
        "course/../../x",
        "C:\\a",
        "file:stream",
        "CON",
        "aux.c",
        "dir/nul.txt",
        "notes?.txt",
        "trailing.",
        "trailing ",
    ] {
        assert!(
            checked_path(Path::new(name)).is_err(),
            "should reject {name}"
        );
    }
    assert!(checked_path(&Path::new("lab").join("src").join("main.c")).is_ok());
    assert!(checked_path(&Path::new("lab").join("..").join("main.c")).is_err());
}

pub struct Listing {
    pub rows: Vec<Entry>,
    pub files: usize,
    pub bytes: u64,
}
pub enum Entry {
    Folder(String),
    File {
        index: usize,
        crc: u32,
        name: String,
        size: u64,
    },
}

/// A line of an archive drawn as a tree.
#[derive(Debug, PartialEq)]
pub enum Branch {
    Folder {
        path: String,
        /// Several names when each folder only holds the next.
        name: String,
        /// How many files are anywhere inside.
        files: usize,
        depth: usize,
        open: bool,
    },
    /// The file at `row` in [`Listing::rows`].
    File { row: usize, depth: usize },
}

#[derive(Default)]
struct Node<'a> {
    path: String,
    name: &'a str,
    files: Vec<usize>,
    folders: Vec<usize>,
    total: usize,
}

impl Listing {
    /// The archive's folders and files in order, leaving out what's inside `closed` folders.
    pub fn tree(&self, closed: &std::collections::HashSet<String>) -> Vec<Branch> {
        let mut nodes = vec![Node::default()];
        let mut at = 0;
        for (row, entry) in self.rows.iter().enumerate() {
            match entry {
                // Not every archive lists the folders above the ones with files.
                Entry::Folder(path) => {
                    at = 0;
                    for name in path.split(['/', '\\']).filter(|name| !name.is_empty()) {
                        let known = nodes[at].folders.iter().find(|&&n| nodes[n].name == name);
                        at = if let Some(&known) = known {
                            known
                        } else {
                            let path = match nodes[at].path.as_str() {
                                "" => name.to_owned(),
                                above => format!("{above}/{name}"),
                            };
                            let new = nodes.len();
                            nodes.push(Node {
                                path,
                                name,
                                ..Node::default()
                            });
                            nodes[at].folders.push(new);
                            new
                        };
                    }
                }
                Entry::File { .. } => nodes[at].files.push(row),
            }
        }
        let name = |row: &usize| match &self.rows[*row] {
            Entry::File { name, .. } => name.to_lowercase(),
            Entry::Folder(_) => String::new(),
        };
        // Folders come after the one they're in, so going backwards totals them in one pass.
        for ix in (0..nodes.len()).rev() {
            let inside: usize = nodes[ix].folders.iter().map(|&n| nodes[n].total).sum();
            nodes[ix].total = nodes[ix].files.len() + inside;
            nodes[ix].files.sort_by_cached_key(name);
        }

        let mut lines = Vec::new();
        let mut waiting = vec![(0, 0)];
        while let Some((mut ix, depth)) = waiting.pop() {
            let mut inner = depth;
            if ix != 0 {
                let mut name = nodes[ix].name.to_owned();
                while let ([], &[only]) = (&nodes[ix].files[..], &nodes[ix].folders[..]) {
                    ix = only;
                    name = format!("{name}/{}", nodes[ix].name);
                }
                let open = !closed.contains(&nodes[ix].path);
                lines.push(Branch::Folder {
                    path: nodes[ix].path.clone(),
                    name,
                    files: nodes[ix].total,
                    depth,
                    open,
                });
                if !open {
                    continue;
                }
                inner += 1;
            }
            // Files first, so they're next to the folder they belong to.
            let files = nodes[ix].files.iter();
            lines.extend(files.map(|&row| Branch::File { row, depth: inner }));
            waiting.extend(nodes[ix].folders.iter().rev().map(|&n| (n, inner)));
        }
        lines
    }
}

#[test]
fn tree_nests_folders_joins_lone_ones_and_hides_closed() {
    let file = |name: &str| Entry::File {
        index: 0,
        crc: 0,
        name: name.into(),
        size: 1,
    };
    let folder = |path: &str| Entry::Folder(path.into());
    let listing = Listing {
        rows: vec![
            file("readme.md"),
            folder("Lab"),
            file("b.txt"),
            file("A.txt"),
            folder("Lab/bin"),
            folder("Lab/bin/lib"),
            file("Node.class"),
            // Its parent is never listed.
            folder("Lab/src/lib"),
            file("Node.java"),
            folder("Lab/src/main"),
            file("App.java"),
        ],
        files: 6,
        bytes: 6,
    };
    let show = |closed: &[&str]| -> Vec<String> {
        let closed = closed.iter().map(|path| (*path).to_owned()).collect();
        let lines = listing.tree(&closed).into_iter();
        lines
            .map(|line| match line {
                Branch::Folder {
                    name, files, depth, ..
                } => format!("{depth} {name} {files}"),
                Branch::File { row, depth } => match &listing.rows[row] {
                    Entry::File { name, .. } => format!("{depth} {name}"),
                    Entry::Folder(_) => panic!("a folder drawn as a file"),
                },
            })
            .collect()
    };
    let all = [
        "0 readme.md",
        "0 Lab 5",
        "1 A.txt",
        "1 b.txt",
        "1 bin/lib 1",
        "2 Node.class",
        "1 src 2",
        "2 lib 1",
        "3 Node.java",
        "2 main 1",
        "3 App.java",
    ];
    assert_eq!(show(&[]), all);
    assert_eq!(show(&["Lab/bin/lib", "Lab/src"]), {
        let mut left = all.to_vec();
        left.truncate(7);
        left.remove(5);
        left
    });
    assert_eq!(show(&["Lab"]), all[..2]);
}

pub fn list(path: &Path) -> Result<Listing> {
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(fs::File::open(path)?))?;
    ensure!(archive.len() <= 10000, "Too many entries");
    let mut groups = std::collections::BTreeMap::<PathBuf, Vec<Entry>>::new();
    let mut files = 0;
    let mut bytes = 0u64;
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index)?;
        let path = entry.enclosed_name().context("Invalid ZIP path")?;
        checked_path(&path)?;
        if entry.is_dir() {
            groups.entry(path).or_default();
            continue;
        }
        ensure!(
            entry.is_file() && !entry.is_symlink(),
            "Links are unsupported"
        );
        let name = path
            .file_name()
            .context("Missing filename")?
            .to_string_lossy()
            .into_owned();
        groups
            .entry(path.parent().context("Missing parent")?.to_owned())
            .or_default()
            .push(Entry::File {
                index,
                name,
                crc: entry.crc32(),
                size: entry.size(),
            });
        files += 1;
        bytes = bytes.saturating_add(entry.size());
    }
    let mut rows = Vec::new();
    for (folder, entries) in groups {
        if !folder.as_os_str().is_empty() {
            rows.push(Entry::Folder(folder.display().to_string()));
        }
        rows.extend(entries);
    }
    Ok(Listing { rows, files, bytes })
}

#[test]
fn zip_groups_files_and_extracts_only_the_selected_entry() -> Result<()> {
    use std::io::Write;
    let dir = cache::unique_temp_path(&std::env::temp_dir().join("rustzone-zip"));
    fs::create_dir(&dir)?;
    let path = dir.join("case.zip");
    let mut writer = zip::ZipWriter::new(fs::File::create_new(&path)?);
    let opts = zip::write::SimpleFileOptions::default();
    writer.add_directory("Case 2/", opts)?;
    writer.start_file("Case 2/demo.java", opts)?;
    writer.write_all(b"demo")?;
    writer.start_file("Case 2/slides.pdf", opts)?;
    writer.write_all(b"slides")?;
    drop(writer.finish()?);
    let listing = list(&path)?;
    assert_eq!((listing.files, listing.bytes), (2, 10));
    assert!(matches!(&listing.rows[0], Entry::Folder(name) if name == "Case 2"));
    let Entry::File { index, crc, .. } = listing.rows[2] else {
        panic!("expected a file")
    };
    let source = dir.join("preview");
    assert!(preview_member(&path, index, crc, "demo.java", &source, 0).is_err());
    let pdf = preview_member(&path, index, crc, "slides.pdf", &source, 0)?;
    assert_eq!(fs::read(pdf)?, b"slides");
    assert_eq!(fs::read_dir(source)?.count(), 1);
    assert!(!dir.join("Case 2").exists());
    assert_eq!(unpack(fs::File::open(path)?, "ZIP", &dir, Some(index))?, 1);
    assert_eq!(fs::read(dir.join("Case 2/slides.pdf"))?, b"slides");
    assert!(!dir.join("Case 2/demo.java").exists());
    fs::remove_dir_all(dir)?;
    Ok(())
}

pub fn image_kind(kind: &str) -> bool {
    matches!(kind, "PNG" | "JPEG" | "JPG" | "WEBP")
}

pub fn preview_member(
    path: &Path,
    index: usize,
    crc: u32,
    name: &str,
    dir: &Path,
    limit: u64,
) -> Result<PathBuf> {
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(fs::File::open(path)?))?;
    let mut entry = archive.by_index(index)?;
    let enclosed = entry.enclosed_name().context("Invalid ZIP path")?;
    checked_path(&enclosed)?;
    ensure!(
        entry.is_file()
            && !entry.is_symlink()
            && entry.crc32() == crc
            && enclosed
                .file_name()
                .is_some_and(|n| n.to_string_lossy() == name),
        "Archive changed, reopen it"
    );
    ensure!(entry.size() <= LIMIT, "File exceeds 512 MiB");
    crate::api::private_dir(dir)?;
    let target = dir.join(cache::sanitize_name(name, "file", 140));
    if target.is_file() {
        cache::maintain_previews(dir.parent().unwrap_or(dir), limit);
        return Ok(target);
    }
    let tmp = cache::unique_temp_path(&target);
    let mut output = fs::File::create_new(&tmp)?;
    let result = (|| -> Result<()> {
        let bytes = std::io::copy(&mut entry.by_ref().take(LIMIT + 1), &mut output)?;
        ensure!(bytes == entry.size(), "Unexpected ZIP entry length");
        drop(output);
        cache::rename_replacing(&tmp, &target)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result?;
    cache::maintain_previews(dir.parent().unwrap_or(dir), limit);
    Ok(target)
}
