# RustZone

A fast, native Brightspace and DMU LearningZone client for students and lecturers, built in Rust with the Rune UI toolkit. Runs on Linux, macOS, Windows, and Android.

![RustZone dashboard](docs/screenshots/dashboard.png)

## Features

### For students
- Browse courses in Tree, Overview, List, or Cards views with a live preview pane
- Read PDF, DOCX, PPTX, XLSX, ODS, HTML, code, and archive files natively without LibreOffice
- Search inside documents and copy text directly from PDFs, Office files, and code blocks
- Track deadlines, announcements, activity feeds, and grades across all courses
- Submit assignments, take quizzes, view rubrics, and export deadlines to `.ics`
- Save local Markdown study notes per topic and sync whole courses for offline use
- Jump anywhere with `Ctrl+K` global search
- Get system notifications for new grades, feedback, and announcements, and reminders before deadlines at the times you choose
- See your next class and what is coming up in Android home screen widgets

### For lecturers
- Automatically enabled on courses where your account has a teaching role
- Create and edit modules, HTML lessons, announcements, assignments, and quizzes
- Upload resources, manage visibility and release conditions, and save local drafts
- Grade individual and group submissions with scores, feedback, rubrics, and file attachments
- Go straight to the next unmarked submission with `N`, and find a saved comment with `C`
- List students with missing work or low marks in **At risk**
- Search the classlist and export gradebook items to CSV

![RustZone lecturer workspace](docs/screenshots/lecturer.png)

### Interface
- Follows your active Omarchy theme, system fonts, and Hyprland corner radius on Linux
- Built-in Settings for theme overrides, font sizing, app zoom (50% to 250%), notifications, and cache management

## Install

On Linux, Files and Content use the default application icons when GTK 3 and Python GObject bindings are available (`gtk3` and `python-gobject` on Arch). Restart RustZone after changing file associations to refresh the icons.

Linux video playback uses GStreamer with the base, good, and libav plugins. Source builds also need the GStreamer base development headers.

- **Prebuilt releases**: Download the latest Linux tarball, macOS DMG, Windows installer or portable zip, or Android APK from [GitHub Releases](https://github.com/qwlsp/rustzone/releases)
- **Arch Linux / Omarchy**: Install [`rustzone-bin`](https://aur.archlinux.org/packages/rustzone-bin) from the AUR, or build locally with `cd packaging && makepkg -si`
- **From source**:
  ```sh
  bin/build
  bin/run
  ```
- **Development build**: Run `cargo run` from the repository root, or `cargo run -- --lecturer-ui` to preview the sample lecturer screens

## Sign in and configuration

- **DMU SSO**: Click **Sign in** in the header (or run `bin/run --login`) to sign in via DMU SSO and capture your session automatically
- **Manual cookie**: Paste a session cookie from the clipboard or pass `--cookie PATH`
- **Other Brightspace institutions**: Override the default host with environment variables:
  ```sh
  RUSTZONE_BASE=https://courses.example.edu RUSTZONE_SSO_PATH=/d2l/home RUSTZONE_ACTIVITY_REGION=eu-west-1 cargo run
  ```
- **Synced notes and drafts**: Set `RUSTZONE_STUDY_DIR` to an absolute path in your synced folder to store Markdown notes, lecturer drafts, and completion marks there

## Notifications and background checks

RustZone checks for updates every 30 minutes while it is open. Turn notifications or background checks off, and pick reminder times, in **Settings > Alerts**.

- **Linux**: To check while RustZone is closed too, turn on the systemd user timer that comes with the package:
  ```sh
  systemctl --user enable --now rustzone-sync.timer
  ```
  The timer runs `rustzone --sync`, which does one check without opening a window. Outside a package install, copy both `packaging/rustzone-sync.*` files to `~/.config/systemd/user` and change the path in `ExecStart`.
- **Android**: Checks run about once an hour, also while RustZone is closed. They also update the calendars you added by link. Add the **Next class** and **Upcoming** widgets from your home screen's widget list.

If your session expires, RustZone tries once to renew it without a window, using your saved sign-in. If that fails, it sends one notification asking you to sign in.

## Keyboard shortcuts

Use Space to play or pause media and the left or right arrow to skip ten seconds.

- `Ctrl+K`: Global Quick Jump search
- `/` or `Ctrl+F`: Search current view or document
- `j` / `k` or arrows: Navigate items
- `h` / `l` or `Enter`: Move up or open item in Tree view
- `[` / `]`: Previous or next item in reader and preview
- `H` / `D` / `A` / `G`: Switch between Courses, Deadlines, Announcements, and All Grades
- `1` / `2` / `3` / `4` / `6`: Switch course tabs (Content, Activity, All Files, Grades, Tools)
- `N` / `C`: While marking, open the next unmarked submission or find a saved comment
- `Ctrl+N`: Open study note for current topic
- `Ctrl+R`: Reload session and data
- `?`: Show all shortcuts

## License

MIT
