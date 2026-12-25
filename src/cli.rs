use crate::{
    api::{Client, Course, Module, Topic},
    cache, reader,
};
use anyhow::Result;
use std::path::PathBuf;

/// Passed by the updater to the version it starts, which then waits for the old one to close.
pub const AFTER_UPDATE: &str = "--after-update";

pub struct CliOptions {
    pub cookie: PathBuf,
    pub initial_course: Option<u64>,
    pub initial_page: Option<u64>,
    pub benchmark: bool,
    pub scroll_check: bool,
    pub onboarding: bool,
}

pub enum CliAction {
    Exit,
    RunGui(CliOptions),
}

pub fn parse_and_maybe_run() -> Result<CliAction> {
    let args: Vec<String> = std::env::args().collect();
    let lecturer_ui = validate_lecturer_ui_flag(&args)?;
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            r#"RustZone — native LearningZone student client

Usage: rustzone [--cookie PATH] [--course ID] [--page ID]

--cookie PATH       Session header file (default: ~/.local/state/rustzone/cookie
                    or /tmp/learningzone-cookie.txt)
--login             Sign in via DMU SSO browser popup and save the session cookie
--onboarding        Launch directly into the guided onboarding wizard
--save-login        Save DMU username & password to the system keyring for auto sign-in
--clear-login       Remove saved DMU credentials from the system keyring
--sync              Check for updates once, send notifications, then exit
--course ID         Open an enrolled course
--page ID           Open an HTML topic within that course
--check             Verify live enrollments and current resources
--download-check    Verify a real document download
--html-check        Parse actual course HTML pages
--json              Output the check report as JSON
--benchmark-frames  Measure redraw pacing for four seconds, then exit
--scroll-check      Also exercise smooth scrolling and report its movement

Keep the cookie file private. Refresh rereads it when your session changes."#
        );
        #[cfg(debug_assertions)]
        println!(
            "\n--lecturer-ui       Preview lecturer screens with sample data; debug builds only, live requests disabled"
        );
        return Ok(CliAction::Exit);
    }
    if lecturer_ui {
        return Ok(CliAction::RunGui(CliOptions {
            cookie: PathBuf::from("/nonexistent/rustzone-lecturer-ui-cookie"),
            initial_course: None,
            initial_page: None,
            benchmark: false,
            scroll_check: false,
            onboarding: false,
        }));
    }

    let cookie = args
        .iter()
        .position(|a| a == "--cookie")
        .map(|i| {
            args.get(i + 1)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("--cookie requires a path"))
        })
        .transpose()?
        .map(PathBuf::from)
        .unwrap_or_else(cache::default_cookie_path);

    if args.iter().any(|a| a == "--clear-login") {
        crate::auth::clear_credentials()?;
        println!("Cleared saved DMU login from system keyring.");
        return Ok(CliAction::Exit);
    }

    if args.iter().any(|a| a == "--save-login") {
        use std::io::{self, Write};
        print!("DMU username (e.g. p1234567): ");
        io::stdout().flush()?;
        let mut username = String::new();
        io::stdin().read_line(&mut username)?;
        let username = username.trim().to_owned();

        print!("DMU password: ");
        io::stdout().flush()?;
        let mut password = zeroize::Zeroizing::new(String::new());
        let read_res = read_password_line(&mut password);
        println!();
        read_res?;
        let password = password.trim_end_matches(['\r', '\n']);

        crate::auth::save_credentials(&username, password)?;
        println!("Saved DMU credentials to system keyring.");
        return Ok(CliAction::Exit);
    }

    if args.iter().any(|a| a == "--login") {
        eprintln!("Signing in to DMU LearningZone…");
        match crate::auth::browser_login(&cookie, false)? {
            crate::auth::LoginOutcome::SignedIn => {
                println!("Signed in and saved session cookie to {}", cookie.display());
            }
            crate::auth::LoginOutcome::InvalidCredentials => {
                anyhow::bail!(
                    "Saved DMU credentials were rejected. Run --save-login to update them."
                );
            }
            crate::auth::LoginOutcome::MfaRequired => {
                anyhow::bail!("MFA approval required.");
            }
            crate::auth::LoginOutcome::NeedsInteractive(reason) => {
                anyhow::bail!("Sign-in did not complete ({reason}).");
            }
            crate::auth::LoginOutcome::Offline => {
                anyhow::bail!("Could not reach the sign-in page. Check your connection.");
            }
            crate::auth::LoginOutcome::Cancelled => {
                anyhow::bail!("Sign-in was cancelled.");
            }
        }
        return Ok(CliAction::Exit);
    }

    if args.iter().any(|a| a == "--sync") {
        println!("{}", crate::sync::run(&cookie, &Default::default())?);
        return Ok(CliAction::Exit);
    }

    if args
        .iter()
        .any(|a| a == "--check" || a == "--download-check" || a == "--html-check")
    {
        run_checks(&args, &cookie)?;
        return Ok(CliAction::Exit);
    }

    let initial_course = args
        .iter()
        .position(|a| a == "--course")
        .map(|i| {
            args.get(i + 1)
                .ok_or_else(|| anyhow::anyhow!("--course requires an ID"))
                .and_then(|s| s.parse::<u64>().map_err(Into::into))
        })
        .transpose()?;

    let scroll_check = args.iter().any(|a| a == "--scroll-check");
    let benchmark = args.iter().any(|a| a == "--benchmark-frames") || scroll_check;
    let onboarding = args.iter().any(|a| a == "--onboarding");

    let initial_page = args
        .iter()
        .position(|a| a == "--page")
        .map(|i| {
            args.get(i + 1)
                .ok_or_else(|| anyhow::anyhow!("--page requires an ID"))
                .and_then(|s| s.parse::<u64>().map_err(Into::into))
        })
        .transpose()?;

    Ok(CliAction::RunGui(CliOptions {
        cookie,
        initial_course,
        initial_page,
        benchmark,
        scroll_check,
        onboarding,
    }))
}

pub(crate) fn validate_lecturer_ui_flag(args: &[String]) -> Result<bool> {
    if !args.iter().any(|a| a == "--lecturer-ui") {
        return Ok(false);
    }
    #[cfg(not(debug_assertions))]
    anyhow::bail!(
        "--lecturer-ui is available only in debug builds. Run: cargo run -- --lecturer-ui"
    );
    #[cfg(debug_assertions)]
    {
        anyhow::ensure!(
            !args.iter().any(|a| matches!(
                a.as_str(),
                "--login"
                    | "--save-login"
                    | "--clear-login"
                    | "--cookie"
                    | "--check"
                    | "--sync"
                    | "--download-check"
                    | "--html-check"
                    | "--course"
                    | "--page"
                    | "--onboarding"
            )),
            "--lecturer-ui cannot be combined with account, session, or live-data actions."
        );
        Ok(true)
    }
}

fn run_checks(args: &[String], cookie: &std::path::Path) -> Result<()> {
    let client = Client::connect(cookie)?;
    let courses = client.courses()?;
    let year = courses.iter().filter_map(Course::year).max();
    let mut report = vec![];
    let mut downloaded = false;
    for course in courses.iter().filter(|c| c.year() == year) {
        let toc = client.toc(course.id)?;
        fn topics(mods: &[Module]) -> Vec<&Topic> {
            mods.iter()
                .flat_map(|m| m.topics.iter().chain(topics(&m.modules)))
                .collect()
        }
        let resources = topics(&toc.modules);
        let mut item = serde_json::json!({
            "id": course.id,
            "name": course.name,
            "resources": resources.len(),
            "thumbnail": client.image(course).is_ok()
        });
        if args.iter().any(|a| a == "--html-check") {
            let mut pages = vec![];
            for topic in resources
                .iter()
                .filter(|t| t.file() && matches!(t.kind().as_str(), "HTML" | "HTM"))
                .take(3)
            {
                let path = client.download(topic)?;
                let html = std::fs::read_to_string(path)?;
                let document = reader::Document::parse(
                    &html,
                    url::Url::parse(crate::instance::origin())?.join(&topic.url)?,
                );
                anyhow::ensure!(
                    !document.blocks.is_empty(),
                    "HTML resource did not contain readable content"
                );
                pages.push(serde_json::json!({
                    "title": topic.title,
                    "blocks": document.blocks.len(),
                    "headings": document.outline.len(),
                    "characters": document.blocks.iter().map(|b| b.plain().len()).sum::<usize>(),
                    "embeds": document.blocks.iter().filter(|b| matches!(b, reader::Block::Embed { .. })).count()
                }));
            }
            item["html_pages"] = serde_json::json!(pages);
        }
        if !downloaded
            && args.iter().any(|a| a == "--download-check")
            && let Some(topic) = resources
                .iter()
                .find(|t| t.file() && matches!(t.kind().as_str(), "PDF" | "PPTX"))
        {
            let path = client.download(topic)?;
            let data = std::fs::read(&path)?;
            anyhow::ensure!(
                data.starts_with(b"%PDF-") || data.starts_with(b"PK\x03\x04"),
                "Downloaded document has an unexpected file signature"
            );
            item["download"] = serde_json::json!({
                "title": topic.title,
                "path": path,
                "bytes": data.len(),
                "signature_verified": true
            });
            downloaded = true;
        }
        report.push(item);
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "connected": true,
            "enrollments": courses.len(),
            "courses": report
        }))?
    );
    crate::api::bench::print_summary();
    Ok(())
}

fn read_password_line(buf: &mut String) -> std::io::Result<usize> {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::System::Console::{
            ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode,
        };
        let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
        let mut old_mode = 0u32;
        let changed = handle != INVALID_HANDLE_VALUE
            && !handle.is_null()
            && unsafe { GetConsoleMode(handle, &mut old_mode) } != 0
            && unsafe { SetConsoleMode(handle, old_mode & !ENABLE_ECHO_INPUT) } != 0;
        static MODE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        unsafe extern "system" fn restore(_: u32) -> i32 {
            unsafe {
                SetConsoleMode(
                    GetStdHandle(STD_INPUT_HANDLE),
                    MODE.load(std::sync::atomic::Ordering::Relaxed),
                );
            }
            0
        }
        use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
        if changed {
            MODE.store(old_mode, std::sync::atomic::Ordering::Relaxed);
            unsafe {
                SetConsoleCtrlHandler(Some(restore), 1);
            }
        }
        let res = std::io::stdin().read_line(buf);
        if changed {
            unsafe {
                SetConsoleCtrlHandler(Some(restore), 0);
            }
            unsafe {
                SetConsoleMode(handle, old_mode);
            }
        }
        res
    }

    #[cfg(not(target_os = "windows"))]
    {
        use std::io::{self, IsTerminal, Read};
        if !io::stdin().is_terminal() {
            return io::stdin().read_line(buf);
        }
        struct Terminal(libc::termios);
        impl Drop for Terminal {
            fn drop(&mut self) {
                // SAFETY: restore the exact settings saved from stdin.
                unsafe {
                    libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.0);
                }
            }
        }
        let mut saved = std::mem::MaybeUninit::uninit();
        // SAFETY: tcgetattr initializes saved on success.
        if unsafe { libc::tcgetattr(libc::STDIN_FILENO, saved.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: tcgetattr succeeded.
        let terminal = Terminal(unsafe { saved.assume_init() });
        let mut mode = terminal.0;
        // Receive Ctrl+C as a byte so unwinding always restores echo.
        mode.c_lflag &= !(libc::ECHO | libc::ISIG | libc::ICANON);
        mode.c_cc[libc::VMIN] = 1;
        mode.c_cc[libc::VTIME] = 0;
        // SAFETY: mode is derived from this terminal's attributes.
        if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &mode) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut bytes = zeroize::Zeroizing::new(Vec::<u8>::new());
        for byte in io::stdin().lock().bytes() {
            match byte? {
                3 | 4 => return Err(io::ErrorKind::Interrupted.into()),
                b'\n' | b'\r' => break,
                8 | 127 => while bytes.pop().is_some_and(|c| c & 0xc0 == 0x80) {},
                21 => {
                    use zeroize::Zeroize;
                    bytes.zeroize();
                }
                b => bytes.push(b),
            }
        }
        buf.push_str(std::str::from_utf8(&bytes).map_err(|_| io::ErrorKind::InvalidData)?);
        Ok(bytes.len())
    }
}
