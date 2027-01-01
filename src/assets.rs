//! Static SVG icons compiled directly into Rune `Icon::svg` descriptors.
//!
//! Icons are Microsoft Fluent System Icons, 20px regular (MIT, see `THIRD_PARTY_NOTICES.md`).
//! The thin outline stroke keeps their 1px lines visible at the 11-16px sizes used here.
//! The brand mark, loading animations, and grade, send, upload, eye, place and calendar view icons are RustZone's own.
use rune::Icon;

pub static ICON_ARCHIVE: Icon = Icon::svg(
    "archive",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M8.5 10a.5.5 0 0 0 0 1h3a.5.5 0 0 0 0-1zM2 4.75C2 3.784 2.784 3 3.75 3h12.5c.966 0 1.75.784 1.75 1.75v1.5c0 .698-.409 1.3-1 1.582V14a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3V7.832A1.75 1.75 0 0 1 2 6.25zM3.75 4a.75.75 0 0 0-.75.75v1.5c0 .414.336.75.75.75h12.5a.75.75 0 0 0 .75-.75v-1.5a.75.75 0 0 0-.75-.75zM4 8v6a2 2 0 0 0 2 2h8a2 2 0 0 0 2-2V8z"/></svg>"#,
);
pub static ICON_LOADING_SWEEP: Icon = Icon::svg(
    "loading-sweep",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 96 96" fill="none" stroke="currentColor" stroke-width="4" stroke-linecap="round"><path d="M48 6A42 42 0 0 1 90 48"/></svg>"#,
);
pub static ICON_LOADER: Icon = Icon::svg(
    "loader",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><path d="M21 12a9 9 0 1 1-6.219-8.56" /></svg>"#,
);
pub static ICON_ARROW: Icon = Icon::svg(
    "arrow",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M10.837 3.13a.5.5 0 0 0-.674.74L16.33 9.5H2.5a.5.5 0 0 0 0 1h13.828l-6.165 5.628a.5.5 0 0 0 .674.739l6.916-6.314a.747.747 0 0 0 0-1.108z"/></svg>"#,
);
pub static ICON_GRADE: Icon = Icon::svg(
    "grade",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><circle cx="10" cy="7.6" r="4.9"/><circle cx="10" cy="7.6" r="1.7"/><path d="M7 11.7V17.4L10 15.6L13 17.4V11.7"/></svg>"#,
);
pub static ICON_MISSED: Icon = Icon::svg(
    "missed",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M6 2a2 2 0 0 0-2 2v5.207a5.5 5.5 0 0 1 1-.185V4a1 1 0 0 1 1-1h4v3.5A1.5 1.5 0 0 0 11.5 8H15v8a1 1 0 0 1-1 1h-3.6a5.5 5.5 0 0 1-.657 1H14a2 2 0 0 0 2-2V7.414a1.5 1.5 0 0 0-.44-1.06l-3.914-3.915A1.5 1.5 0 0 0 10.586 2zm8.793 5H11.5a.5.5 0 0 1-.5-.5V3.207zM8.682 17.682a4.5 4.5 0 1 0-6.364-6.364a4.5 4.5 0 0 0 6.364 6.364m-4.95-4.95a.5.5 0 0 1 .707 0l1.06 1.06l1.062-1.06a.5.5 0 1 1 .707.707L6.207 14.5l1.06 1.06a.5.5 0 1 1-.707.708l-1.06-1.06l-1.06 1.06a.5.5 0 1 1-.708-.708l1.06-1.06l-1.06-1.06a.5.5 0 0 1 0-.708"/></svg>"#,
);
pub static ICON_HOME: Icon = Icon::svg(
    "home",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M8.998 2.388a1.5 1.5 0 0 1 2.005 0l5.5 4.942A1.5 1.5 0 0 1 17 8.445V15.5a1.5 1.5 0 0 1-1.5 1.5H13a1.5 1.5 0 0 1-1.5-1.5V12a.5.5 0 0 0-.5-.5H9a.5.5 0 0 0-.5.5v3.5A1.5 1.5 0 0 1 7 17H4.5A1.5 1.5 0 0 1 3 15.5V8.445c0-.425.18-.83.498-1.115zm1.336.744a.5.5 0 0 0-.668 0l-5.5 4.942A.5.5 0 0 0 4 8.445V15.5a.5.5 0 0 0 .5.5H7a.5.5 0 0 0 .5-.5V12A1.5 1.5 0 0 1 9 10.5h2a1.5 1.5 0 0 1 1.5 1.5v3.5a.5.5 0 0 0 .5.5h2.5a.5.5 0 0 0 .5-.5V8.445a.5.5 0 0 0-.166-.371z"/></svg>"#,
);
pub static ICON_BACK: Icon = Icon::svg(
    "back",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M9.159 16.867a.5.5 0 1 0 .674-.739l-6.168-5.63h13.831a.5.5 0 0 0 0-1H3.668l6.165-5.629a.5.5 0 0 0-.674-.738L2.243 9.445a.75.75 0 0 0-.24.631a.75.75 0 0 0 .24.477z"/></svg>"#,
);
pub static ICON_DISCUSSION: Icon = Icon::svg(
    "discussion",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M10 2a8 8 0 1 1-3.613 15.14l-.121-.065l-3.645.91a.5.5 0 0 1-.62-.441v-.082l.014-.083l.91-3.644l-.063-.12a8 8 0 0 1-.83-2.887l-.025-.382L2 10a8 8 0 0 1 8-8m0 1a7 7 0 0 0-6.106 10.425a.5.5 0 0 1 .063.272l-.014.094l-.756 3.021l3.024-.754a.5.5 0 0 1 .188-.01l.091.021l.087.039A7 7 0 1 0 10 3m.5 8a.5.5 0 0 1 .09.992L10.5 12h-3a.5.5 0 0 1-.09-.992L7.5 11zm2-3a.5.5 0 0 1 .09.992L12.5 9h-5a.5.5 0 0 1-.09-.992L7.5 8z"/></svg>"#,
);
pub static ICON_PEOPLE: Icon = Icon::svg(
    "people",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M4.5 6.75a2.25 2.25 0 1 1 4.5 0a2.25 2.25 0 0 1-4.5 0M6.75 3.5a3.25 3.25 0 1 0 0 6.5a3.25 3.25 0 0 0 0-6.5m5.687 11.645c.538.22 1.215.355 2.063.355c1.881 0 2.921-.668 3.469-1.434a2.9 2.9 0 0 0 .521-1.36a2 2 0 0 0 .01-.137V12.5A1.5 1.5 0 0 0 17 11h-4.63c.24.29.42.629.525 1H17a.5.5 0 0 1 .5.5v.054l-.005.05a1.9 1.9 0 0 1-.34.88c-.327.459-1.037 1.016-2.655 1.016c-.732 0-1.278-.114-1.687-.281c-.082.28-.201.596-.376.926M1.5 13a2 2 0 0 1 2-2H10a2 2 0 0 1 2 2v.084l-.002.04l-.01.135a3.95 3.95 0 0 1-.67 1.806C10.617 16.08 9.263 17 6.75 17s-3.867-.92-4.568-1.934a3.95 3.95 0 0 1-.67-1.807a3 3 0 0 1-.012-.175zm1 .06v.018l.007.083a2.95 2.95 0 0 0 .498 1.336C3.492 15.201 4.513 16 6.75 16s3.258-.799 3.745-1.503a2.95 2.95 0 0 0 .498-1.336q.006-.057.006-.083l.001-.017V13a1 1 0 0 0-1-1H3.5a1 1 0 0 0-1 1zM13 7.5a1.5 1.5 0 1 1 3 0a1.5 1.5 0 0 1-3 0M14.5 5a2.5 2.5 0 1 0 0 5a2.5 2.5 0 0 0 0-5"/></svg>"#,
);
pub static ICON_PLAY: Icon = Icon::svg(
    "play",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M17.222 8.685a1.5 1.5 0 0 1 0 2.628l-10 5.498A1.5 1.5 0 0 1 5 15.496V4.502a1.5 1.5 0 0 1 2.223-1.314z"/></svg>"#,
);
pub static ICON_PAUSE: Icon = Icon::svg(
    "pause",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M5 2a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h2a2 2 0 0 0 2-2V4a2 2 0 0 0-2-2zm8 0a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h2a2 2 0 0 0 2-2V4a2 2 0 0 0-2-2z"/></svg>"#,
);
pub static ICON_MUTED: Icon = Icon::svg(
    "muted",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M11.996 3.006c0-.873-1.04-1.327-1.68-.733L6.444 5.866a.5.5 0 0 1-.34.134H3.496a1.5 1.5 0 0 0-1.5 1.5v5a1.5 1.5 0 0 0 1.5 1.5h2.608a.5.5 0 0 1 .34.133l3.872 3.594c.64.593 1.68.14 1.68-.733zM7.124 6.599l3.872-3.593v13.988L7.124 13.4a1.5 1.5 0 0 0-1.02-.4H3.496a.5.5 0 0 1-.5-.5v-5a.5.5 0 0 1 .5-.5h2.608a1.5 1.5 0 0 0 1.02-.4m6.019 1.047a.5.5 0 0 1 .707 0l1.646 1.647l1.646-1.647a.5.5 0 1 1 .708.707L16.203 10l1.647 1.646a.5.5 0 1 1-.708.707l-1.646-1.646l-1.646 1.646a.5.5 0 1 1-.707-.707L14.789 10l-1.646-1.647a.5.5 0 0 1 0-.707"/></svg>"#,
);
pub static ICON_BACK_TEN: Icon = Icon::svg(
    "back-ten",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M2.998 3.5a.5.5 0 1 1 1 0v2.206a7.996 7.996 0 0 1 13.161 1.74a.5.5 0 1 1-.896.444A6.996 6.996 0 0 0 4.252 7h3.246a.5.5 0 0 1 0 1h-4a.5.5 0 0 1-.5-.5zM8 10.5a.5.5 0 0 0-.777-.416l-1.5 1a.5.5 0 0 0 .554.832L7 11.434V16.5a.5.5 0 0 0 1 0zm4.503-.5c-.935 0-1.597.437-1.996 1.13c-.376.653-.504 1.507-.504 2.37s.128 1.717.504 2.37c.399.693 1.061 1.13 1.996 1.13s1.597-.437 1.996-1.13c.376-.653.504-1.507.504-2.37s-.128-1.717-.504-2.37C14.1 10.436 13.438 10 12.503 10m-1.5 3.5c0-.793.122-1.44.37-1.872c.227-.393.565-.628 1.13-.628s.903.235 1.13.628c.248.432.37 1.079.37 1.872s-.122 1.44-.37 1.872c-.227.393-.565.628-1.13.628s-.903-.235-1.13-.628c-.248-.432-.37-1.078-.37-1.872"/></svg>"#,
);
pub static ICON_FORWARD_TEN: Icon = Icon::svg(
    "forward-ten",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M16.999 3.5a.5.5 0 1 0-1 0v2.202A7.996 7.996 0 0 0 2.841 7.445a.5.5 0 1 0 .896.445A6.996 6.996 0 0 1 15.75 7H12.5a.5.5 0 0 0 0 1h4a.5.5 0 0 0 .5-.5zm-6.493 7.63c.399-.693 1.061-1.13 1.996-1.13s1.597.437 1.996 1.13c.376.653.504 1.507.504 2.37s-.128 1.717-.504 2.37c-.399.693-1.061 1.13-1.996 1.13s-1.597-.437-1.996-1.13c-.376-.653-.504-1.507-.504-2.37s.128-1.717.504-2.37m.867.498c-.249.432-.371 1.079-.371 1.872s.122 1.44.37 1.872c.227.393.565.628 1.13.628s.903-.235 1.13-.628c.248-.432.37-1.078.37-1.872c0-.793-.122-1.44-.37-1.872c-.227-.393-.565-.628-1.13-.628s-.903.235-1.13.628M7.999 10.5a.5.5 0 0 0-.777-.416l-1.5 1a.5.5 0 1 0 .554.832L7 11.434V16.5a.5.5 0 0 0 1 0z"/></svg>"#,
);
pub static ICON_VOLUME: Icon = Icon::svg(
    "volume",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M11.996 3.006c0-.873-1.04-1.327-1.68-.733L6.444 5.866a.5.5 0 0 1-.34.134H3.496a1.5 1.5 0 0 0-1.5 1.5v5a1.5 1.5 0 0 0 1.5 1.5h2.608a.5.5 0 0 1 .34.133l3.872 3.594c.64.593 1.68.14 1.68-.733zM7.124 6.599l3.872-3.593v13.988L7.124 13.4a1.5 1.5 0 0 0-1.02-.4H3.496a.5.5 0 0 1-.5-.5v-5a.5.5 0 0 1 .5-.5h2.608a1.5 1.5 0 0 0 1.02-.4m8.132-1.972a.5.5 0 0 1 .706.04a8 8 0 0 1 0 10.666a.5.5 0 0 1-.745-.667a7 7 0 0 0 0-9.333a.5.5 0 0 1 .039-.706m-1.176 8.306a.5.5 0 0 1-.183-.683a4.5 4.5 0 0 0 0-4.5a.5.5 0 1 1 .865-.5a5.5 5.5 0 0 1 .001 5.5a.5.5 0 0 1-.683.183"/></svg>"#,
);
pub static ICON_NEWS: Icon = Icon::svg(
    "news",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M5 6.5a.5.5 0 0 1 .5-.5h7a.5.5 0 0 1 0 1h-7a.5.5 0 0 1-.5-.5M10.5 9a.5.5 0 0 0 0 1h2a.5.5 0 0 0 0-1zm-.5 3.5a.5.5 0 0 1 .5-.5h2a.5.5 0 0 1 0 1h-2a.5.5 0 0 1-.5-.5M5.5 9a.5.5 0 0 0-.5.5v3a.5.5 0 0 0 .5.5h3a.5.5 0 0 0 .5-.5v-3a.5.5 0 0 0-.5-.5zm.5 3v-2h2v2zM2 5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2v1a2 2 0 0 1 2 2v5.5a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 2 13.5zm13 0a1 1 0 0 0-1-1H4a1 1 0 0 0-1 1v8.5A1.5 1.5 0 0 0 4.5 15h11a1.5 1.5 0 0 0 1.5-1.5V8a1 1 0 0 0-1-1v6.5a.5.5 0 0 1-1 0z"/></svg>"#,
);
pub static ICON_BELL: Icon = Icon::svg(
    "bell",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M9.998 2c3.149 0 5.744 2.335 5.984 5.355l.014.223l.004.224l-.001 3.596l.925 2.222q.034.081.053.167l.016.086l.008.132a1 1 0 0 1-.749.963l-.116.027l-.135.01l-3.501-.001l-.005.161a2.5 2.5 0 0 1-4.99 0l-.005-.161H3.999a1 1 0 0 1-.26-.034l-.124-.042a1 1 0 0 1-.603-1.052l.021-.128l.043-.128l.923-2.219L4 7.793l.004-.225C4.127 4.451 6.771 2 9.998 2M11.5 15.004h-3l.007.141a1.5 1.5 0 0 0 1.349 1.348L10 16.5a1.5 1.5 0 0 0 1.493-1.355zM9.998 3c-2.623 0-4.77 1.924-4.98 4.385l-.014.212L5 7.802V11.5l-.038.192l-.963 2.313l11.958.002l.045-.002l-.964-2.313L15 11.5V7.812l-.004-.204C14.891 5.035 12.695 3 9.998 3"/></svg>"#,
);
pub static ICON_BOOK: Icon = Icon::svg(
    "book",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M10 16c-.456.607-1.182 1-2 1H3.5A1.5 1.5 0 0 1 2 15.5v-11A1.5 1.5 0 0 1 3.5 3H8c.818 0 1.544.393 2 1c.456-.607 1.182-1 2-1h4.5A1.5 1.5 0 0 1 18 4.5v11a1.5 1.5 0 0 1-1.5 1.5H12a2.5 2.5 0 0 1-2-1M3 4.5v11a.5.5 0 0 0 .5.5H8a1.5 1.5 0 0 0 1.5-1.5v-9A1.5 1.5 0 0 0 8 4H3.5a.5.5 0 0 0-.5.5m7.5 10A1.5 1.5 0 0 0 12 16h4.5a.5.5 0 0 0 .5-.5v-11a.5.5 0 0 0-.5-.5H12a1.5 1.5 0 0 0-1.5 1.5z"/></svg>"#,
);
pub static ICON_BRAND: Icon = Icon::svg(
    "brand",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024"><path fill="currentColor" fill-rule="evenodd" d="M164 336H310C374 336 416 376 416 436C416 482 390 516 346 530L424 688H348L278 538H230V688H164ZM230 396V480H306C334 480 350 462 350 438C350 414 334 396 306 396Z"/><path fill="none" stroke="currentColor" stroke-width="38" stroke-linecap="butt" stroke-linejoin="round" d="M458 402C458 368 484 352 516 352C548 352 570 370 570 398C570 424 552 442 516 466L462 504H586"/><path fill="currentColor" d="M642 336H708V624H858V688H642Z"/></svg>"#,
);
pub static ICON_BRAND_BAR: Icon = Icon::svg(
    "brand-bar",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024"><rect x="448" y="566" width="138" height="36" rx="3" fill="currentColor"/></svg>"#,
);
pub static ICON_EYE: Icon = Icon::svg(
    "eye",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><path d="M2 10C3.9 6.6 6.7 4.9 10 4.9S16.1 6.6 18 10C16.1 13.4 13.3 15.1 10 15.1S3.9 13.4 2 10Z"/><circle cx="10" cy="10" r="2.5"/></svg>"#,
);
pub static ICON_EYE_OFF: Icon = Icon::svg(
    "eye-off",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><path d="M7.9 5.2C8.6 5 9.3 4.9 10 4.9C13.3 4.9 16.1 6.6 18 10C17.4 11.1 16.7 12 15.9 12.8M13 14.6C12 14.9 11 15.1 10 15.1C6.7 15.1 3.9 13.4 2 10C2.9 8.4 4 7.2 5.2 6.4M8.3 8.3A2.5 2.5 0 0 0 11.7 11.7M3.4 3.4L16.6 16.6"/></svg>"#,
);
pub static ICON_EDIT: Icon = Icon::svg(
    "edit",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M17.181 2.927a2.975 2.975 0 0 0-4.259-.054l-9.375 9.375a2.44 2.44 0 0 0-.656 1.194l-.877 3.95a.5.5 0 0 0 .596.597l3.927-.873a2.5 2.5 0 0 0 1.234-.678l9.358-9.358a2.975 2.975 0 0 0 .052-4.153m-3.552.653a1.975 1.975 0 1 1 2.793 2.793l-.671.671l-2.793-2.792zm-1.378 1.38l2.793 2.792l-7.98 7.98a1.5 1.5 0 0 1-.744.409l-3.16.702l.708-3.183c.059-.267.193-.511.386-.704z"/></svg>"#,
);
pub static ICON_CALENDAR: Icon = Icon::svg(
    "calendar",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M7 11a1 1 0 1 0 0-2a1 1 0 0 0 0 2m1 2a1 1 0 1 1-2 0a1 1 0 0 1 2 0m2-2a1 1 0 1 0 0-2a1 1 0 0 0 0 2m1 2a1 1 0 1 1-2 0a1 1 0 0 1 2 0m2-2a1 1 0 1 0 0-2a1 1 0 0 0 0 2m4-5.5A2.5 2.5 0 0 0 14.5 3h-9A2.5 2.5 0 0 0 3 5.5v9A2.5 2.5 0 0 0 5.5 17h9a2.5 2.5 0 0 0 2.5-2.5zM4 7h12v7.5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 4 14.5zm1.5-3h9A1.5 1.5 0 0 1 16 5.5V6H4v-.5A1.5 1.5 0 0 1 5.5 4"/></svg>"#,
);
/// The calendar's own icons, drawn to stay clear at 14px.
pub static ICON_CALENDAR_DAY: Icon = Icon::svg(
    "calendar-day",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><rect x="2.8" y="4" width="14.4" height="13" rx="3"/><path d="M6.6 2.4V5.2M13.4 2.4V5.2"/><path d="M2.8 8.2H17.2"/><rect x="10.7" y="11" width="3.4" height="3.2" rx="1" fill="currentColor"/></svg>"#,
);
pub static ICON_CALENDAR_MONTH: Icon = Icon::svg(
    "calendar-month",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><rect x="2.8" y="3" width="14.4" height="14" rx="3"/><path d="M2.8 7.7H17.2M2.8 12.3H17.2M7.6 7.7V17M12.4 7.7V17"/></svg>"#,
);
pub static ICON_CALENDAR_WEEK: Icon = Icon::svg(
    "calendar-week",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><rect x="2.8" y="3" width="14.4" height="14" rx="3"/><path d="M7.6 3V17M12.4 3V17"/></svg>"#,
);
pub static ICON_CALENDAR_ADD: Icon = Icon::svg(
    "calendar-add",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><path d="M17.2 9.4V7A3 3 0 0 0 14.2 4H5.8A3 3 0 0 0 2.8 7V14A3 3 0 0 0 5.8 17H9.6M2.8 8.2H17.2M6.6 2.4V5.2M13.4 2.4V5.2M14.6 12V17.6M11.8 14.8H17.4"/></svg>"#,
);
pub static ICON_PLACE: Icon = Icon::svg(
    "place",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><path d="M10 17.6C10 17.6 4.4 12.9 4.4 8.2A5.6 5.6 0 0 1 15.6 8.2C15.6 12.9 10 17.6 10 17.6Z"/><circle cx="10" cy="8.2" r="2"/></svg>"#,
);
pub static ICON_MORE: Icon = Icon::svg(
    "more",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="currentColor"><circle cx="4.4" cy="10" r="1.5"/><circle cx="10" cy="10" r="1.5"/><circle cx="15.6" cy="10" r="1.5"/></svg>"#,
);
pub static ICON_CAP: Icon = Icon::svg(
    "cap",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M8.506 3.4a3 3 0 0 1 2.988 0l7.255 4.166a.5.5 0 0 1 0 .867L16 10.01v4.49a.5.5 0 0 1-.146.354l-.002.001l-.002.003l-.007.006l-.023.022l-.08.074q-.105.095-.301.248a8 8 0 0 1-1.141.733A9.1 9.1 0 0 1 10 17a9.1 9.1 0 0 1-4.298-1.06a8 8 0 0 1-1.14-.733a6 6 0 0 1-.382-.322A.53.53 0 0 1 4 14.5v-4.488L2 8.863v4.636a.5.5 0 0 1-1 0V8a.5.5 0 0 1 .26-.439zm2.988 9.198a3 3 0 0 1-2.988 0L5 10.585v3.691q.07.06.173.14a7 7 0 0 0 1 .642c.88.47 2.175.941 3.827.941a8.1 8.1 0 0 0 3.827-.94A7 7 0 0 0 15 14.276v-3.692zm-.498-8.33a2 2 0 0 0-1.992 0l-6.5 3.731l6.5 3.732a2 2 0 0 0 1.992 0l6.5-3.732z"/></svg>"#,
);
pub static ICON_CHECK: Icon = Icon::svg(
    "check",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M3.374 10.168a.5.5 0 0 0-.748.664l4 4.5a.5.5 0 0 0 .728.022l10.5-10.5a.5.5 0 0 0-.707-.708L7.02 14.271z"/></svg>"#,
);
pub static ICON_CHEVRON: Icon = Icon::svg(
    "chevron",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M7.646 4.147a.5.5 0 0 1 .707-.001l5.484 5.465a.55.55 0 0 1 0 .779l-5.484 5.465a.5.5 0 0 1-.706-.708L12.812 10L7.647 4.854a.5.5 0 0 1-.001-.707"/></svg>"#,
);
pub static ICON_CHEVRON_LEFT: Icon = Icon::svg(
    "chevron-left",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M12.353 15.854a.5.5 0 0 1-.707.001L6.162 10.39a.55.55 0 0 1 0-.78l5.484-5.464a.5.5 0 1 1 .706.708L7.188 10l5.164 5.147a.5.5 0 0 1 .001.707"/></svg>"#,
);
pub static ICON_CLIPBOARD_CHECK: Icon = Icon::svg(
    "clipboard-check",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M8.5 2a1.5 1.5 0 0 0-1.415 1H5.5A1.5 1.5 0 0 0 4 4.5v12A1.5 1.5 0 0 0 5.5 18h9a1.5 1.5 0 0 0 1.5-1.5v-12A1.5 1.5 0 0 0 14.5 3h-1.585A1.5 1.5 0 0 0 11.5 2zM8 3.5a.5.5 0 0 1 .5-.5h3a.5.5 0 0 1 0 1h-3a.5.5 0 0 1-.5-.5M5.5 4h1.585A1.5 1.5 0 0 0 8.5 5h3a1.5 1.5 0 0 0 1.415-1H14.5a.5.5 0 0 1 .5.5v12a.5.5 0 0 1-.5.5h-9a.5.5 0 0 1-.5-.5v-12a.5.5 0 0 1 .5-.5"/><path stroke-width="1.1" stroke-linecap="round" d="M7.5 9H12.5M7.5 12.5H12.5"/></svg>"#,
);
pub static ICON_CLIPBOARD: Icon = Icon::svg(
    "clipboard",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M7.085 3A1.5 1.5 0 0 1 8.5 2h3a1.5 1.5 0 0 1 1.415 1H14.5A1.5 1.5 0 0 1 16 4.5v12a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 4 16.5v-12A1.5 1.5 0 0 1 5.5 3zM8.5 3a.5.5 0 0 0 0 1h3a.5.5 0 0 0 0-1zM7.085 4H5.5a.5.5 0 0 0-.5.5v12a.5.5 0 0 0 .5.5h9a.5.5 0 0 0 .5-.5v-12a.5.5 0 0 0-.5-.5h-1.585A1.5 1.5 0 0 1 11.5 5h-3a1.5 1.5 0 0 1-1.415-1"/></svg>"#,
);
pub static ICON_CLOCK: Icon = Icon::svg(
    "clock",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M10 2a8 8 0 1 1 0 16a8 8 0 0 1 0-16m0 1a7 7 0 1 0 0 14a7 7 0 0 0 0-14m-.5 2a.5.5 0 0 1 .492.41L10 5.5V10h2.5a.5.5 0 0 1 .09.992L12.5 11h-3a.5.5 0 0 1-.492-.41L9 10.5v-5a.5.5 0 0 1 .5-.5"/></svg>"#,
);
pub static ICON_CLOSE: Icon = Icon::svg(
    "close",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="m4.089 4.216l.057-.07a.5.5 0 0 1 .638-.057l.07.057L10 9.293l5.146-5.147a.5.5 0 0 1 .638-.057l.07.057a.5.5 0 0 1 .057.638l-.057.07L10.707 10l5.147 5.146a.5.5 0 0 1 .057.638l-.057.07a.5.5 0 0 1-.638.057l-.07-.057L10 10.707l-5.146 5.147a.5.5 0 0 1-.638.057l-.07-.057a.5.5 0 0 1-.057-.638l.057-.07L9.293 10L4.146 4.854a.5.5 0 0 1-.057-.638l.057-.07z"/></svg>"#,
);
pub static ICON_COLUMNS: Icon = Icon::svg(
    "columns",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M6 3a3 3 0 0 0-3 3v8a3 3 0 0 0 3 3h8a3 3 0 0 0 3-3V6a3 3 0 0 0-3-3zM4 6a2 2 0 0 1 2-2h3.5v12H6a2 2 0 0 1-2-2zm6.5 10V4H14a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2z"/></svg>"#,
);
pub static ICON_COMPACT: Icon = Icon::svg(
    "compact",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M3 6a3 3 0 0 1 3-3h8a3 3 0 0 1 3 3v8a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3zm3-2a2 2 0 0 0-2 2v1h12V6a2 2 0 0 0-2-2zm10 4H4v4h12zM4 14a2 2 0 0 0 2 2h8a2 2 0 0 0 2-2v-1H4z"/></svg>"#,
);
pub static ICON_COPY: Icon = Icon::svg(
    "copy",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M7 7H5a2 2 0 0 0-2 2v6a2 2 0 0 0 2 2h4a2 2 0 0 0 2-2h1a3 3 0 0 1-3 3H5a3 3 0 0 1-3-3V9a3 3 0 0 1 3-3h2zm8-5a3 3 0 0 1 3 3v6a3 3 0 0 1-3 3h-4a3 3 0 0 1-3-3V5a3 3 0 0 1 3-3zm-4 1a2 2 0 0 0-2 2v6a2 2 0 0 0 2 2h4a2 2 0 0 0 2-2V5a2 2 0 0 0-2-2z"/></svg>"#,
);
pub static ICON_DOWNLOAD: Icon = Icon::svg(
    "download",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M15.5 17a.5.5 0 0 1 .09.992L15.5 18h-11a.5.5 0 0 1-.09-.992L4.5 17zM10 2.002a.5.5 0 0 1 .492.41l.008.09l-.004 11.794l3.645-3.648a.5.5 0 0 1 .638-.059l.07.058a.5.5 0 0 1 .058.638l-.058.07l-4.492 4.5a.5.5 0 0 1-.255.136l-.106.01a.5.5 0 0 1-.395-.195l-4.457-4.451a.5.5 0 0 1 .637-.766l.07.058l3.645 3.641L9.5 2.502a.5.5 0 0 1 .5-.5"/></svg>"#,
);
pub static ICON_EXTERNAL: Icon = Icon::svg(
    "external",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M6 4a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h8a2 2 0 0 0 2-2v-2.5a.5.5 0 0 1 1 0V14a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3V6a3 3 0 0 1 3-3h2.5a.5.5 0 0 1 0 1zm5-.5a.5.5 0 0 1 .5-.5h5a.5.5 0 0 1 .5.5v5a.5.5 0 0 1-1 0V4.707l-4.146 4.147a.5.5 0 0 1-.708-.708L15.293 4H11.5a.5.5 0 0 1-.5-.5"/></svg>"#,
);
pub static ICON_FILE_PDF: Icon = Icon::svg(
    "file-pdf",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M3 12a2 2 0 1 1 0 4H2v1.5a.5.5 0 0 1-1 0v-5a.5.5 0 0 1 .5-.5zm-1 3h1a1 1 0 1 0 0-2H2zm6-3a2 2 0 0 1 2 2v2a2 2 0 0 1-2 2H6.5a.5.5 0 0 1-.5-.5v-5a.5.5 0 0 1 .5-.5zm-1 5h1a1 1 0 0 0 1-1v-2a1 1 0 0 0-1-1H7zm7.1-4.99a.5.5 0 0 1 0 .98L14 13h-2v1.5h1.5a.5.5 0 0 1 0 1H12v2a.5.5 0 0 1-1 0v-5a.5.5 0 0 1 .5-.5H14zM10.587 2a1.5 1.5 0 0 1 1.06.44l3.914 3.914a1.5 1.5 0 0 1 .44 1.06V16a2 2 0 0 1-2 2h-1.087q.085-.236.087-.5V17h1a1 1 0 0 0 1-1v-2.386a1.49 1.49 0 0 0 0-2.23V8h-3.5A1.5 1.5 0 0 1 10 6.5V3H6a1 1 0 0 0-1 1v7.632a2.8 2.8 0 0 0-1-.527V4a2 2 0 0 1 2-2zM11 6.5a.5.5 0 0 0 .5.5h3.293L11 3.207z"/></svg>"#,
);
pub static ICON_FILE_SHEET: Icon = Icon::svg(
    "file-sheet",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M6 10.5A1.5 1.5 0 0 1 7.5 9h5a1.5 1.5 0 0 1 1.5 1.5v4a1.5 1.5 0 0 1-1.5 1.5h-5A1.5 1.5 0 0 1 6 14.5zM8 15v-2H7v1.5a.5.5 0 0 0 .5.5zm1-3h4v-1.5a.5.5 0 0 0-.5-.5H9zm0 3h3.5a.5.5 0 0 0 .5-.5V13H9zm-1.5-5a.5.5 0 0 0-.5.5V12h1v-2zM6 2a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h8a2 2 0 0 0 2-2V7.414a1.5 1.5 0 0 0-.44-1.06l-3.914-3.915A1.5 1.5 0 0 0 10.586 2zM5 4a1 1 0 0 1 1-1h4v3.5A1.5 1.5 0 0 0 11.5 8H15v8a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1zm9.793 3H11.5a.5.5 0 0 1-.5-.5V3.207z"/></svg>"#,
);
pub static ICON_FILE_SLIDES: Icon = Icon::svg(
    "file-slides",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M5.5 7a.5.5 0 0 0 0 1h4a.5.5 0 0 0 0-1zm0 2.5a.5.5 0 0 0 0 1h7a.5.5 0 0 0 0-1zm-.5 3a.5.5 0 0 1 .5-.5h5a.5.5 0 0 1 0 1h-5a.5.5 0 0 1-.5-.5M4.5 4A2.5 2.5 0 0 0 2 6.5v7A2.5 2.5 0 0 0 4.5 16h11a2.5 2.5 0 0 0 2.5-2.5v-7A2.5 2.5 0 0 0 15.5 4zM3 6.5A1.5 1.5 0 0 1 4.5 5h11A1.5 1.5 0 0 1 17 6.5v7a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 3 13.5z"/></svg>"#,
);
pub static ICON_FILE_ZIP: Icon = Icon::svg(
    "file-zip",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M6.982 3c.464 0 .91.185 1.238.513L9.707 5H15.5A2.5 2.5 0 0 1 18 7.5v7a2.5 2.5 0 0 1-2.5 2.5H15v.538a.46.46 0 0 1-.462.462h-3.076l-.094-.01a.46.46 0 0 1-.368-.452V17H4.5A2.5 2.5 0 0 1 2 14.5v-9A2.5 2.5 0 0 1 4.5 3zM13 13a1 1 0 0 0-1 1v3h2v-3a1 1 0 0 0-1-1M8.146 7.56a1.5 1.5 0 0 1-1.06.44H3v6.5A1.5 1.5 0 0 0 4.5 16H11v-2a2 2 0 1 1 4 0v2h.5a1.5 1.5 0 0 0 1.5-1.5v-7A1.5 1.5 0 0 0 15.5 6H9.707zM13 12h-1.5a.5.5 0 0 1 0-1H13zm1.5-2a.5.5 0 0 1 0 1H13v-1zM13 10h-1.5a.5.5 0 0 1 0-1H13zm1.5-2a.5.5 0 0 1 0 1H13V8zM13 8h-1.5a.5.5 0 0 1 0-1H13zM4.5 4A1.5 1.5 0 0 0 3 5.5V7h4.086a.5.5 0 0 0 .353-.146L8.793 5.5l-1.28-1.28a.75.75 0 0 0-.53-.22z"/></svg>"#,
);
pub static ICON_FILE: Icon = Icon::svg(
    "file",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M6 2a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h8a2 2 0 0 0 2-2V7.414a1.5 1.5 0 0 0-.44-1.06l-3.914-3.915A1.5 1.5 0 0 0 10.586 2zM5 4a1 1 0 0 1 1-1h4v3.5A1.5 1.5 0 0 0 11.5 8H15v8a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1zm9.793 3H11.5a.5.5 0 0 1-.5-.5V3.207z"/></svg>"#,
);
pub static ICON_FILE_TEXT: Icon = Icon::svg(
    "file_text",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M6.5 10a.5.5 0 0 0 0 1h7a.5.5 0 0 0 0-1zm0 2a.5.5 0 0 0 0 1h7a.5.5 0 0 0 0-1zm0 2a.5.5 0 0 0 0 1h7a.5.5 0 0 0 0-1zM4 4a2 2 0 0 1 2-2h4.586a1.5 1.5 0 0 1 1.06.44l3.915 3.914A1.5 1.5 0 0 1 16 7.414V16a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2zm2-1a1 1 0 0 0-1 1v12a1 1 0 0 0 1 1h8a1 1 0 0 0 1-1V8h-3.5A1.5 1.5 0 0 1 10 6.5V3zm5.5 4h3.293L11 3.207V6.5a.5.5 0 0 0 .5.5"/></svg>"#,
);
pub static ICON_FILTER: Icon = Icon::svg(
    "filter",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M7.5 13h5a.5.5 0 0 1 .09.992L12.5 14h-5a.5.5 0 0 1-.09-.992zh5zm-2-4h9a.5.5 0 0 1 .09.992L14.5 10h-9a.5.5 0 0 1-.09-.992zh9zm-2-4h13a.5.5 0 0 1 .09.992L16.5 6h-13a.5.5 0 0 1-.09-.992zh13z"/></svg>"#,
);
pub static ICON_FOLDER: Icon = Icon::svg(
    "folder",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M4.5 3A2.5 2.5 0 0 0 2 5.5v9A2.5 2.5 0 0 0 4.5 17h11a2.5 2.5 0 0 0 2.5-2.5v-7A2.5 2.5 0 0 0 15.5 5H9.707L8.22 3.513A1.75 1.75 0 0 0 6.982 3zM3 5.5A1.5 1.5 0 0 1 4.5 4h2.482a.75.75 0 0 1 .53.22l1.28 1.28L7.44 6.854A.5.5 0 0 1 7.086 7H3zM3 8h4.086a1.5 1.5 0 0 0 1.06-.44L9.707 6H15.5A1.5 1.5 0 0 1 17 7.5v7a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 3 14.5z"/></svg>"#,
);
pub static ICON_FOLDER_OPEN: Icon = Icon::svg(
    "folder_open",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M3 5.5v6.604l1.5-2.6a3 3 0 0 1 2.599-1.5H15V7.5A1.5 1.5 0 0 0 13.5 6h-4a.5.5 0 0 1-.353-.146L7.44 4.146A.5.5 0 0 0 7.086 4H4.5A1.5 1.5 0 0 0 3 5.5m1.284 10.485q.106.015.22.015H13.9a2 2 0 0 0 1.732-1l2.163-3.745a1.5 1.5 0 0 0-1.3-2.25H7.1a2 2 0 0 0-1.732 1L3.205 13.75a1.5 1.5 0 0 0 1.079 2.235M2 14.46V5.5A2.5 2.5 0 0 1 4.5 3h2.586a1.5 1.5 0 0 1 1.06.44L9.708 5H13.5A2.5 2.5 0 0 1 16 7.5v.505h.496c1.925 0 3.128 2.083 2.166 3.75L16.499 15.5a3 3 0 0 1-2.598 1.5h-9.4q-.095 0-.186-.007a2.46 2.46 0 0 1-1.438-.592A2.5 2.5 0 0 1 2 14.461"/></svg>"#,
);
pub static ICON_GRID: Icon = Icon::svg(
    "grid",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M7.5 11A1.5 1.5 0 0 1 9 12.5v4A1.5 1.5 0 0 1 7.5 18h-4A1.5 1.5 0 0 1 2 16.5v-4A1.5 1.5 0 0 1 3.5 11zm9 0a1.5 1.5 0 0 1 1.5 1.5v4a1.5 1.5 0 0 1-1.5 1.5h-4a1.5 1.5 0 0 1-1.5-1.5v-4a1.5 1.5 0 0 1 1.5-1.5zm-9 1h-4a.5.5 0 0 0-.5.5v4a.5.5 0 0 0 .5.5h4a.5.5 0 0 0 .5-.5v-4a.5.5 0 0 0-.5-.5m9 0h-4a.5.5 0 0 0-.5.5v4a.5.5 0 0 0 .5.5h4a.5.5 0 0 0 .5-.5v-4a.5.5 0 0 0-.5-.5m-9-10A1.5 1.5 0 0 1 9 3.5v4A1.5 1.5 0 0 1 7.5 9h-4A1.5 1.5 0 0 1 2 7.5v-4A1.5 1.5 0 0 1 3.5 2zm9 0A1.5 1.5 0 0 1 18 3.5v4A1.5 1.5 0 0 1 16.5 9h-4A1.5 1.5 0 0 1 11 7.5v-4A1.5 1.5 0 0 1 12.5 2zm-9 1h-4a.5.5 0 0 0-.5.5v4a.5.5 0 0 0 .5.5h4a.5.5 0 0 0 .5-.5v-4a.5.5 0 0 0-.5-.5m9 0h-4a.5.5 0 0 0-.5.5v4a.5.5 0 0 0 .5.5h4a.5.5 0 0 0 .5-.5v-4a.5.5 0 0 0-.5-.5"/></svg>"#,
);
pub static ICON_HELP: Icon = Icon::svg(
    "help",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M10 2a8 8 0 1 1 0 16a8 8 0 0 1 0-16m0 1a7 7 0 1 0 0 14a7 7 0 0 0 0-14m0 10.5a.75.75 0 1 1 0 1.5a.75.75 0 0 1 0-1.5m0-8a2.5 2.5 0 0 1 1.651 4.377l-.154.125l-.219.163l-.087.072a2 2 0 0 0-.156.149c-.339.36-.535.856-.535 1.614a.5.5 0 0 1-1 0c0-1.012.293-1.752.805-2.298a3 3 0 0 1 .356-.323l.247-.185l.118-.1A1.5 1.5 0 1 0 8.5 8a.5.5 0 0 1-1 .001A2.5 2.5 0 0 1 10 5.5"/></svg>"#,
);
pub static ICON_KEY: Icon = Icon::svg(
    "key",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M15 6a1 1 0 1 1-2 0a1 1 0 0 1 2 0m-2.5-4C9.424 2 7 4.424 7 7.5c0 .397.04.796.122 1.175c.058.27-.008.504-.142.638l-4.54 4.54A1.5 1.5 0 0 0 2 14.915V16.5A1.5 1.5 0 0 0 3.5 18h2A1.5 1.5 0 0 0 7 16.5V16h1a1 1 0 0 0 1-1v-1h1a1 1 0 0 0 1-1v-.18c.493.134 1.007.18 1.5.18c3.076 0 5.5-2.424 5.5-5.5S15.576 2 12.5 2M8 7.5C8 4.976 9.976 3 12.5 3S17 4.976 17 7.5S15.024 12 12.5 12c-.66 0-1.273-.095-1.776-.347A.5.5 0 0 0 10 12.1v.9H9a1 1 0 0 0-1 1v1H7a1 1 0 0 0-1 1v.5a.5.5 0 0 1-.5.5h-2a.5.5 0 0 1-.5-.5v-1.586a.5.5 0 0 1 .146-.353l4.541-4.541c.432-.432.522-1.044.412-1.556A4.6 4.6 0 0 1 8 7.5"/></svg>"#,
);
pub static ICON_LAYERS: Icon = Icon::svg(
    "layers",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M10.505 3.117a1 1 0 0 0-1.011 0l-6.01 3.52a1 1 0 0 0 .003 1.726l6.009 3.502a1 1 0 0 0 1.007 0l6.009-3.502a1 1 0 0 0 .001-1.727zM9.494 4.276a1 1 0 0 1 1.01 0l5.504 3.223l-5.505 3.209a1 1 0 0 1-1.007 0L3.99 7.499zM3.07 9.65l6.438 3.623a1 1 0 0 0 .98 0l6.438-3.623a1 1 0 0 1-.415 1.26l-6.01 3.502a1 1 0 0 1-1.006 0l-6.01-3.502a1 1 0 0 1-.415-1.26m0 2.453l6.438 3.622a1 1 0 0 0 .98 0l6.438-3.622a1 1 0 0 1-.415 1.26l-6.01 3.502a1 1 0 0 1-1.006 0l-6.01-3.502a1 1 0 0 1-.415-1.26"/></svg>"#,
);
pub static ICON_LINK: Icon = Icon::svg(
    "link",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M8 6a.5.5 0 0 1 .09.992L8 7H6a3 3 0 0 0-.197 5.994L6 13h2a.5.5 0 0 1 .09.992L8 14H6a4 4 0 0 1-.22-7.994L6 6zm6 0a4 4 0 0 1 .22 7.994L14 14h-2a.5.5 0 0 1-.09-.992L12 13h2a3 3 0 0 0 .197-5.994L14 7h-2a.5.5 0 0 1-.09-.992L12 6zM6 9.5h8a.5.5 0 0 1 .09.992L14 10.5H6a.5.5 0 0 1-.09-.992zh8z"/></svg>"#,
);
pub static ICON_LIST: Icon = Icon::svg(
    "list",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M3 5.5a1 1 0 1 0 0-2a1 1 0 0 0 0 2m3-1a.5.5 0 0 1 .5-.5h11a.5.5 0 0 1 0 1h-11a.5.5 0 0 1-.5-.5m0 5a.5.5 0 0 1 .5-.5h11a.5.5 0 0 1 0 1h-11a.5.5 0 0 1-.5-.5m.5 4.5a.5.5 0 0 0 0 1h11a.5.5 0 0 0 0-1zm-2.5.5a1 1 0 1 1-2 0a1 1 0 0 1 2 0m-1-4a1 1 0 1 0 0-2a1 1 0 0 0 0 2"/></svg>"#,
);
pub static ICON_LOCK: Icon = Icon::svg(
    "lock",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M10 1a4 4 0 0 1 4 4v2.05a2.5 2.5 0 0 1 2 2.45v6a2.5 2.5 0 0 1-2.5 2.5h-7A2.5 2.5 0 0 1 4 15.5v-6a2.5 2.5 0 0 1 2-2.45V5a4 4 0 0 1 4-4M6.5 8A1.5 1.5 0 0 0 5 9.5v6A1.5 1.5 0 0 0 6.5 17h7a1.5 1.5 0 0 0 1.5-1.5v-6A1.5 1.5 0 0 0 13.5 8zm3.5 3.5a1 1 0 1 1 0 2a1 1 0 0 1 0-2M10 2a3 3 0 0 0-3 3v2h6V5a3 3 0 0 0-3-3"/></svg>"#,
);
pub static ICON_MINUS: Icon = Icon::svg(
    "minus",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M3 10a.5.5 0 0 1 .5-.5h13a.5.5 0 0 1 0 1h-13A.5.5 0 0 1 3 10"/></svg>"#,
);
pub static ICON_OPEN: Icon = Icon::svg(
    "open",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M6 4a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h8a2 2 0 0 0 2-2v-2.5a.5.5 0 0 1 1 0V14a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3V6a3 3 0 0 1 3-3h2.5a.5.5 0 0 1 0 1zm5-.5a.5.5 0 0 1 .5-.5h5a.5.5 0 0 1 .5.5v5a.5.5 0 0 1-1 0V4.707l-4.146 4.147a.5.5 0 0 1-.708-.708L15.293 4H11.5a.5.5 0 0 1-.5-.5"/></svg>"#,
);
pub static ICON_PAPERCLIP: Icon = Icon::svg(
    "paperclip",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="m4.828 10.485l5.657-5.657a3 3 0 0 1 4.243 4.243L8.01 15.788a1.5 1.5 0 0 1-2.121-2.121l6.01-6.01a.5.5 0 1 0-.707-.708l-6.01 6.01a2.5 2.5 0 0 0 3.535 3.536l6.718-6.717A4 4 0 1 0 9.778 4.12L4.12 9.778a.5.5 0 0 0 .707.707"/></svg>"#,
);
pub static ICON_PLUS: Icon = Icon::svg(
    "plus",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M10 2.5a.5.5 0 0 1 .5.5v6.5H17a.5.5 0 0 1 0 1h-6.5V17a.5.5 0 0 1-1 0v-6.5H3a.5.5 0 0 1 0-1h6.5V3a.5.5 0 0 1 .5-.5"/></svg>"#,
);
pub static ICON_REFRESH: Icon = Icon::svg(
    "refresh",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M11.414 3.635a.5.5 0 0 0 0-.707L9.293.807a.5.5 0 0 0-.707.707l.997.997a7.5 7.5 0 0 0-4.075 13.495a.5.5 0 0 0 .6-.8A6.5 6.5 0 0 1 10.066 3.5q.037 0 .073-.005L8.586 5.049a.5.5 0 0 0 .707.707zM8.586 16.363a.5.5 0 0 0 0 .707l2.121 2.121a.5.5 0 0 0 .707-.707l-.997-.997a7.5 7.5 0 0 0 4.075-13.495a.5.5 0 1 0-.6.8q.369.277.704.61A6.5 6.5 0 0 1 9.934 16.5l-.074.004l1.554-1.554a.5.5 0 1 0-.707-.707z"/></svg>"#,
);
pub static ICON_SAVE: Icon = Icon::svg(
    "save",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M3 5a2 2 0 0 1 2-2h8.379a2 2 0 0 1 1.414.586l1.621 1.621A2 2 0 0 1 17 6.621V15a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zm2-1a1 1 0 0 0-1 1v10a1 1 0 0 0 1 1v-4.5A1.5 1.5 0 0 1 6.5 10h7a1.5 1.5 0 0 1 1.5 1.5V16a1 1 0 0 0 1-1V6.621a1 1 0 0 0-.293-.707l-1.621-1.621A1 1 0 0 0 13.379 4H13v2.5A1.5 1.5 0 0 1 11.5 8h-4A1.5 1.5 0 0 1 6 6.5V4zm2 0v2.5a.5.5 0 0 0 .5.5h4a.5.5 0 0 0 .5-.5V4zm7 12v-4.5a.5.5 0 0 0-.5-.5h-7a.5.5 0 0 0-.5.5V16z"/></svg>"#,
);
pub static ICON_SEARCH: Icon = Icon::svg(
    "search",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M13.73 14.436a6.5 6.5 0 1 1 .707-.707l3.416 3.418a.5.5 0 0 1-.637.764l-.07-.057zm-.71-.71q.385-.32.707-.706a5.5 5.5 0 1 0-.707.707"/></svg>"#,
);
pub static ICON_SETTINGS: Icon = Icon::svg(
    "settings",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M1.911 7.383a8.5 8.5 0 0 1 1.78-3.08a.5.5 0 0 1 .54-.135l1.918.686a1 1 0 0 0 1.32-.762l.366-2.006a.5.5 0 0 1 .388-.4a8.5 8.5 0 0 1 3.554 0a.5.5 0 0 1 .388.4l.366 2.006a1 1 0 0 0 1.32.762l1.919-.686a.5.5 0 0 1 .54.136a8.5 8.5 0 0 1 1.78 3.079a.5.5 0 0 1-.153.535l-1.555 1.32a1 1 0 0 0 0 1.524l1.555 1.32a.5.5 0 0 1 .152.535a8.5 8.5 0 0 1-1.78 3.08a.5.5 0 0 1-.54.135l-1.918-.686a1 1 0 0 0-1.32.762l-.366 2.007a.5.5 0 0 1-.388.399a8.5 8.5 0 0 1-3.554 0a.5.5 0 0 1-.388-.4l-.366-2.006a1 1 0 0 0-1.32-.762l-1.918.686a.5.5 0 0 1-.54-.136a8.5 8.5 0 0 1-1.78-3.079a.5.5 0 0 1 .152-.535l1.555-1.32a1 1 0 0 0 0-1.524l-1.555-1.32a.5.5 0 0 1-.152-.535m1.06-.006l1.294 1.098a2 2 0 0 1 0 3.05l-1.293 1.098c.292.782.713 1.51 1.244 2.152l1.596-.57q.155-.055.315-.085a2 2 0 0 1 2.326 1.609l.304 1.669a7.6 7.6 0 0 0 2.486 0l.304-1.67a1.998 1.998 0 0 1 2.641-1.524l1.596.571a7.5 7.5 0 0 0 1.245-2.152l-1.294-1.098a1.998 1.998 0 0 1 0-3.05l1.294-1.098a7.5 7.5 0 0 0-1.245-2.152l-1.596.57a2 2 0 0 1-2.64-1.524l-.305-1.669a7.6 7.6 0 0 0-2.486 0l-.304 1.669a2 2 0 0 1-2.64 1.525l-1.597-.571a7.5 7.5 0 0 0-1.244 2.152M7.502 10a2.5 2.5 0 1 1 5 0a2.5 2.5 0 0 1-5 0m1 0a1.5 1.5 0 1 0 3 0a1.5 1.5 0 0 0-3 0"/></svg>"#,
);
pub static ICON_SIDEBAR: Icon = Icon::svg(
    "sidebar",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M15 4a3 3 0 0 1 3 3v6a3 3 0 0 1-3 3H5a3 3 0 0 1-3-3V7a3 3 0 0 1 3-3zM8.5 15H15a2 2 0 0 0 2-2V7a2 2 0 0 0-2-2H8.5zM5 5a2 2 0 0 0-2 2v6a2 2 0 0 0 2 2h2.5V5z"/></svg>"#,
);
pub static ICON_SLIDES: Icon = Icon::svg(
    "slides",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M5.5 7a.5.5 0 0 0 0 1h4a.5.5 0 0 0 0-1zm0 2.5a.5.5 0 0 0 0 1h7a.5.5 0 0 0 0-1zm-.5 3a.5.5 0 0 1 .5-.5h5a.5.5 0 0 1 0 1h-5a.5.5 0 0 1-.5-.5M4.5 4A2.5 2.5 0 0 0 2 6.5v7A2.5 2.5 0 0 0 4.5 16h11a2.5 2.5 0 0 0 2.5-2.5v-7A2.5 2.5 0 0 0 15.5 4zM3 6.5A1.5 1.5 0 0 1 4.5 5h11A1.5 1.5 0 0 1 17 6.5v7a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 3 13.5z"/></svg>"#,
);
pub static ICON_SORT: Icon = Icon::svg(
    "sort",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M2.354 7.354L4.998 4.71V16.5a.5.5 0 0 0 1 0V4.705l2.649 2.65a.5.5 0 0 0 .707-.708l-3.49-3.49l-.01-.01A.5.5 0 0 0 5.5 3h-.002a.5.5 0 0 0-.383.179L1.646 6.647a.5.5 0 1 0 .708.707m15.293 5.292l-2.644 2.644V3.5a.5.5 0 0 0-1 0v11.795l-2.65-2.65a.5.5 0 0 0-.707.708l3.49 3.49l.01.01a.5.5 0 0 0 .355.147h.002a.5.5 0 0 0 .383-.179l3.468-3.468a.5.5 0 1 0-.707-.707"/></svg>"#,
);
pub static ICON_STAR: Icon = Icon::svg(
    "star",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M9.104 2.9a1 1 0 0 1 1.794 0l1.93 3.91l4.317.628a1 1 0 0 1 .554 1.706l-3.124 3.044l.738 4.3a1 1 0 0 1-1.451 1.054l-3.86-2.03l-3.862 2.03a1 1 0 0 1-1.45-1.055l.737-4.299l-3.124-3.044a1 1 0 0 1 .554-1.706l4.317-.627zm.897.442l-1.93 3.911a1 1 0 0 1-.753.547L3 8.428l3.124 3.044a1 1 0 0 1 .287.885l-.737 4.3l3.86-2.03a1 1 0 0 1 .931 0l3.861 2.03l-.737-4.3a1 1 0 0 1 .287-.885L17 8.428L12.683 7.8a1 1 0 0 1-.752-.547z"/></svg>"#,
);
pub static ICON_STAR_FILLED: Icon = Icon::svg(
    "star_filled",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M9.104 2.9a1 1 0 0 1 1.794 0l1.93 3.91l4.317.628a1 1 0 0 1 .554 1.706l-3.124 3.044l.738 4.3a1 1 0 0 1-1.451 1.054l-3.86-2.03l-3.862 2.03a1 1 0 0 1-1.45-1.055l.737-4.299l-3.124-3.044a1 1 0 0 1 .554-1.706l4.317-.627z"/></svg>"#,
);
pub static ICON_TRASH: Icon = Icon::svg(
    "trash",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M8.5 4h3a1.5 1.5 0 0 0-3 0m-1 0a2.5 2.5 0 0 1 5 0h5a.5.5 0 0 1 0 1h-1.054l-1.194 10.344A3 3 0 0 1 12.272 18H7.728a3 3 0 0 1-2.98-2.656L3.554 5H2.5a.5.5 0 0 1 0-1zM5.741 15.23A2 2 0 0 0 7.728 17h4.544a2 2 0 0 0 1.987-1.77L15.439 5H4.561zM8.5 7.5A.5.5 0 0 1 9 8v6a.5.5 0 0 1-1 0V8a.5.5 0 0 1 .5-.5M12 8a.5.5 0 0 0-1 0v6a.5.5 0 0 0 1 0z"/></svg>"#,
);
pub static ICON_TYPE: Icon = Icon::svg(
    "type",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M6 2a.5.5 0 0 1 .467.319l2.43 6.25l.009.022l.17.437l-.527 1.404l-.456-1.17H3.907l-.94 2.42a.5.5 0 1 1-.933-.363L3.095 8.59l.008-.021l2.432-6.251A.5.5 0 0 1 6 2M4.297 8.262h3.408L6.001 3.88zm8.171-2.94a.5.5 0 0 0-.935.002L7.154 17H6.5a.5.5 0 0 0 0 1h2a.5.5 0 0 0 0-1h-.278l1.125-3h5.373l1.149 3H15.5a.5.5 0 1 0 0 1h2a.5.5 0 1 0 0-1h-.56zM14.337 13H9.722l2.283-6.09z"/></svg>"#,
);
/// Handing work in. Drawn here, as is `ICON_UPLOAD`.
pub static ICON_SEND: Icon = Icon::svg(
    "send",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><path d="M17.2 2.8L2.8 7.9L8.9 11.1L12.1 17.2Z"/><path d="M17.2 2.8L8.9 11.1"/></svg>"#,
);
/// Choosing or uploading files.
pub static ICON_UPLOAD: Icon = Icon::svg(
    "upload",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><path d="M6.5 14.5H5.6A3.3 3.3 0 0 1 5.3 7.9A4.9 4.9 0 0 1 14.7 7.9A3.3 3.3 0 0 1 14.4 14.5H13.5"/><path d="M10 17.2V10.2"/><path d="M7.5 12.5L10 10L12.5 12.5"/></svg>"#,
);
pub static ICON_VIDEO: Icon = Icon::svg(
    "video",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M5 4a3 3 0 0 0-3 3v6a3 3 0 0 0 3 3h5a3 3 0 0 0 3-3v-.321l3.037 2.097a1.25 1.25 0 0 0 1.96-1.029V6.252a1.25 1.25 0 0 0-1.96-1.028L13 7.32V7a3 3 0 0 0-3-3zm8 4.536l3.605-2.49a.25.25 0 0 1 .392.206v7.495a.25.25 0 0 1-.392.206L13 11.463zM3 7a2 2 0 0 1 2-2h5a2 2 0 0 1 2 2v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/></svg>"#,
);

pub static ICON_QUESTION_CHOICE: Icon = Icon::svg(
    "question-choice",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M10 15a5 5 0 1 0 0-10a5 5 0 0 0 0 10m0-13a8 8 0 1 0 0 16a8 8 0 0 0 0-16m-7 8a7 7 0 1 1 14 0a7 7 0 0 1-14 0"/></svg>"#,
);
pub static ICON_QUESTION_TOGGLE: Icon = Icon::svg(
    "question-toggle",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M14 12a2 2 0 1 0 0-4a2 2 0 0 0 0 4M2 10a4 4 0 0 1 4-4h8a4 4 0 0 1 0 8H6a4 4 0 0 1-4-4m4-3a3 3 0 0 0 0 6h8a3 3 0 1 0 0-6z"/></svg>"#,
);
pub static ICON_QUESTION_SELECT: Icon = Icon::svg(
    "question-select",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M5.854 4.354a.5.5 0 1 0-.708-.708L3.5 5.293l-.646-.647a.5.5 0 1 0-.708.708l1 1a.5.5 0 0 0 .708 0zM8 5.5a.5.5 0 0 1 .5-.5h9a.5.5 0 0 1 0 1h-9a.5.5 0 0 1-.5-.5m0 5a.5.5 0 0 1 .5-.5h9a.5.5 0 0 1 0 1h-9a.5.5 0 0 1-.5-.5m.5 4.5a.5.5 0 0 0 0 1h9a.5.5 0 0 0 0-1zm-2.646-.854a.5.5 0 0 1 0 .708l-2 2a.5.5 0 0 1-.708 0l-1-1a.5.5 0 0 1 .708-.708l.646.647l1.646-1.647a.5.5 0 0 1 .708 0"/></svg>"#,
);
pub static ICON_QUESTION_SHORT: Icon = Icon::svg(
    "question-short",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M10.5 6H13v.5a.5.5 0 0 0 1 0v-1a.5.5 0 0 0-.5-.5h-7a.5.5 0 0 0-.5.5v1a.5.5 0 0 0 1 0V6h2.5v8H9a.5.5 0 0 0 0 1h2a.5.5 0 0 0 0-1h-.5zM2 6a3 3 0 0 1 3-3h10a3 3 0 0 1 3 3v8a3 3 0 0 1-3 3H5a3 3 0 0 1-3-3zm3-2a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V6a2 2 0 0 0-2-2z"/></svg>"#,
);
pub static ICON_QUESTION_MULTI_SHORT: Icon = Icon::svg(
    "question-multi-short",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M5.5 5a.5.5 0 0 0 0 1h9a.5.5 0 0 0 0-1zm1 6a1.5 1.5 0 1 0 0-3a1.5 1.5 0 0 0 0 3m0-1a.5.5 0 1 1 0-1a.5.5 0 0 1 0 1M8 13.5a1.5 1.5 0 1 1-3 0a1.5 1.5 0 0 1 3 0m-1 0a.5.5 0 1 0-1 0a.5.5 0 0 0 1 0m2-4a.5.5 0 0 1 .5-.5h5a.5.5 0 0 1 0 1h-5a.5.5 0 0 1-.5-.5m.5 3.5a.5.5 0 0 0 0 1h5a.5.5 0 0 0 0-1zM6 3a3 3 0 0 0-3 3v8a3 3 0 0 0 3 3h8a3 3 0 0 0 3-3V6a3 3 0 0 0-3-3zM4 6a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2z"/></svg>"#,
);
pub static ICON_QUESTION_BLANKS: Icon = Icon::svg(
    "question-blanks",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M6.5 6a.5.5 0 0 0 0 1h7a.5.5 0 0 0 0-1zM6 9.5a.5.5 0 0 1 .5-.5h4a.5.5 0 0 1 0 1h-4a.5.5 0 0 1-.5-.5m.5 2.5a.5.5 0 0 0 0 1h7a.5.5 0 0 0 0-1zM17 5.5A2.5 2.5 0 0 0 14.5 3h-9A2.5 2.5 0 0 0 3 5.5v9A2.5 2.5 0 0 0 5.5 17h9a2.5 2.5 0 0 0 2.5-2.5zM5.5 4h9A1.5 1.5 0 0 1 16 5.5v9a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 4 14.5v-9A1.5 1.5 0 0 1 5.5 4"/></svg>"#,
);
pub static ICON_QUESTION_MATCHING: Icon = Icon::svg(
    "question-matching",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M12.146 3.146a.5.5 0 0 1 .708 0l3 3a.5.5 0 0 1 0 .708l-3 3a.5.5 0 0 1-.708-.708L14.293 7H4.5a.5.5 0 0 1 0-1h9.793l-2.147-2.146a.5.5 0 0 1 0-.708m-4.292 7a.5.5 0 0 1 0 .708L5.707 13H15.5a.5.5 0 0 1 0 1H5.707l2.147 2.146a.5.5 0 0 1-.708.708l-3-3a.5.5 0 0 1 0-.708l3-3a.5.5 0 0 1 .708 0"/></svg>"#,
);
pub static ICON_QUESTION_ORDERING: Icon = Icon::svg(
    "question-ordering",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M5 1.5a.5.5 0 0 0-.385-.487a.51.51 0 0 0-.564.266a3.5 3.5 0 0 1-.317.471a3 3 0 0 1-.957.803a.5.5 0 1 0 .447.894c.3-.15.558-.336.776-.529V5.5a.5.5 0 0 0 1 0zM2.646 7.646a.5.5 0 0 0 .704.71l.007-.005l.043-.036A1.5 1.5 0 0 1 4.313 8c.227.004.41.065.524.149c.096.07.163.17.163.351c0 .202-.07.32-.21.436c-.152.126-.349.224-.619.357l-.145.072c-.313.157-.702.364-1.005.697c-.322.354-.521.819-.521 1.438a.5.5 0 0 0 .5.5h2.5a.5.5 0 0 0 0-1H3.59a1 1 0 0 1 .17-.265c.166-.183.402-.32.714-.475l.12-.06c.263-.128.585-.286.835-.496C5.758 9.431 6 9.048 6 8.5c0-.504-.223-.9-.568-1.155C5.106 7.103 4.7 7.006 4.326 7h-.009a2.5 2.5 0 0 0-1.655.632l-.01.008l-.003.004l-.001.001zm.016-.014l-.016.014s.101-.09.016-.014M4.25 15a.5.5 0 1 0 0 1c.343 0 .532.097.628.183a.37.37 0 0 1 .129.298c-.008.194-.186.519-.757.519c-.412 0-.626-.102-.723-.166a.4.4 0 0 1-.088-.076l-.004-.005a.5.5 0 0 0-.882.47v.002l.001.001l.002.004l.003.006l.01.016l.023.04q.029.046.079.106c.067.08.165.177.302.268c.278.186.69.334 1.277.334c1.03 0 1.726-.675 1.756-1.481a1.37 1.37 0 0 0-.396-1.02c.278-.282.41-.65.396-1.018C5.976 13.675 5.279 13 4.25 13c-.587 0-.999.148-1.277.334a1.4 1.4 0 0 0-.38.374l-.025.04l-.009.016l-.003.006l-.002.003v.002l-.001.001a.5.5 0 0 0 .882.47l.004-.004a.4.4 0 0 1 .088-.076c.097-.064.31-.166.723-.166c.57 0 .75.325.757.519a.37.37 0 0 1-.13.298c-.095.086-.284.183-.627.183m-.815-.753l-.002.003v-.001l.005-.008l.004-.008l.003-.004l.001-.003l.001-.002zM8.5 4a.5.5 0 1 0 0 1h8a.5.5 0 0 0 0-1zm0 5a.5.5 0 1 0 0 1h8a.5.5 0 0 0 0-1zM8 14.5a.5.5 0 0 1 .5-.5h8a.5.5 0 1 1 0 1h-8a.5.5 0 0 1-.5-.5"/></svg>"#,
);
pub static ICON_QUESTION_WRITTEN: Icon = Icon::svg(
    "question-written",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M12.922 2.873A2.975 2.975 0 0 1 17.13 7.08l-9.358 9.358a2.5 2.5 0 0 1-1.234.678l-3.926.873a.5.5 0 0 1-.597-.597l.877-3.95c.101-.452.329-.867.656-1.194zm3.535.743a1.975 1.975 0 0 0-2.828-.036l-.671.672l2.793 2.792l.67-.671c.758-.758.774-1.98.036-2.757m-1.413 4.135L12.25 4.96l-7.996 7.996a1.44 1.44 0 0 0-.387.704l-.707 3.183l3.159-.702c.282-.063.54-.205.744-.409zM2.5 3h8.88l-1 1H2.5a.5.5 0 0 1 0-1m0 3h5.88L7.378 7H2.5a.5.5 0 0 1 0-1m0 3h2.879l-1 1H2.5a.5.5 0 0 1 0-1"/></svg>"#,
);
pub static ICON_QUESTION_CALCULATOR: Icon = Icon::svg(
    "question-calculator",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M8 11a1 1 0 1 1-2 0a1 1 0 0 1 2 0m0 3a1 1 0 1 1-2 0a1 1 0 0 1 2 0m5-2a1 1 0 1 0 0-2a1 1 0 0 0 0 2m1 2a1 1 0 1 1-2 0a1 1 0 0 1 2 0m-4-2a1 1 0 1 0 0-2a1 1 0 0 0 0 2m1 2a1 1 0 1 1-2 0a1 1 0 0 1 2 0M7.5 4A1.5 1.5 0 0 0 6 5.5v1A1.5 1.5 0 0 0 7.5 8h5A1.5 1.5 0 0 0 14 6.5v-1A1.5 1.5 0 0 0 12.5 4zM7 5.5a.5.5 0 0 1 .5-.5h5a.5.5 0 0 1 .5.5v1a.5.5 0 0 1-.5.5h-5a.5.5 0 0 1-.5-.5zm9 10a2.5 2.5 0 0 1-2.5 2.5h-7A2.5 2.5 0 0 1 4 15.5v-11A2.5 2.5 0 0 1 6.5 2h7A2.5 2.5 0 0 1 16 4.5zm-1-11A1.5 1.5 0 0 0 13.5 3h-7A1.5 1.5 0 0 0 5 4.5v11A1.5 1.5 0 0 0 6.5 17h7a1.5 1.5 0 0 0 1.5-1.5z"/></svg>"#,
);
pub static ICON_QUESTION_SIGNIFICANT: Icon = Icon::svg(
    "question-significant",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width=".25" stroke-linejoin="round"><path fill="currentColor" d="M4.04 3.804A.5.5 0 0 1 4.5 3.5h11a.5.5 0 1 1 0 1H5.675l4.553 4.732a.5.5 0 0 1 .023.667L5.57 15.5h9.93a.5.5 0 1 1 0 1h-11a.5.5 0 0 1-.384-.82l5.08-6.078L4.14 4.347a.5.5 0 0 1-.1-.543"/></svg>"#,
);

pub fn icon_by_name(name: &str) -> &'static Icon {
    match name {
        "question-choice" => &ICON_QUESTION_CHOICE,
        "question-toggle" => &ICON_QUESTION_TOGGLE,
        "question-select" => &ICON_QUESTION_SELECT,
        "question-short" => &ICON_QUESTION_SHORT,
        "question-multi-short" => &ICON_QUESTION_MULTI_SHORT,
        "question-blanks" => &ICON_QUESTION_BLANKS,
        "question-matching" => &ICON_QUESTION_MATCHING,
        "question-ordering" => &ICON_QUESTION_ORDERING,
        "question-written" => &ICON_QUESTION_WRITTEN,
        "question-calculator" => &ICON_QUESTION_CALCULATOR,
        "question-significant" => &ICON_QUESTION_SIGNIFICANT,

        "archive" => &ICON_ARCHIVE,
        "arrow" => &ICON_ARROW,
        "grade" => &ICON_GRADE,
        "missed" => &ICON_MISSED,
        "home" => &ICON_HOME,
        "back" => &ICON_BACK,
        "discussion" => &ICON_DISCUSSION,
        "people" => &ICON_PEOPLE,
        "play" => &ICON_PLAY,
        "pause" => &ICON_PAUSE,
        "muted" => &ICON_MUTED,
        "back-ten" => &ICON_BACK_TEN,
        "forward-ten" => &ICON_FORWARD_TEN,
        "volume" => &ICON_VOLUME,
        "news" => &ICON_NEWS,
        "bell" => &ICON_BELL,
        "book" => &ICON_BOOK,
        "brand" => &ICON_BRAND,
        "brand-bar" => &ICON_BRAND_BAR,
        "calendar" => &ICON_CALENDAR,
        "more" => &ICON_MORE,
        "calendar-day" => &ICON_CALENDAR_DAY,
        "calendar-month" => &ICON_CALENDAR_MONTH,
        "calendar-week" => &ICON_CALENDAR_WEEK,
        "calendar-add" => &ICON_CALENDAR_ADD,
        "place" => &ICON_PLACE,
        "eye" => &ICON_EYE,
        "eye-off" => &ICON_EYE_OFF,
        "edit" => &ICON_EDIT,
        "cap" => &ICON_CAP,
        "check" => &ICON_CHECK,
        "chevron" => &ICON_CHEVRON,
        "chevron-left" => &ICON_CHEVRON_LEFT,
        "clipboard-check" => &ICON_CLIPBOARD_CHECK,
        "clipboard" => &ICON_CLIPBOARD,
        "clock" => &ICON_CLOCK,
        "close" => &ICON_CLOSE,
        "columns" => &ICON_COLUMNS,
        "compact" => &ICON_COMPACT,
        "copy" => &ICON_COPY,
        "download" => &ICON_DOWNLOAD,
        "external" => &ICON_EXTERNAL,
        "file-pdf" => &ICON_FILE_PDF,
        "file-sheet" => &ICON_FILE_SHEET,
        "file-slides" => &ICON_FILE_SLIDES,
        "file-zip" => &ICON_FILE_ZIP,
        "file" => &ICON_FILE,
        "file_text" => &ICON_FILE_TEXT,
        "filter" => &ICON_FILTER,
        "folder" => &ICON_FOLDER,
        "folder_open" => &ICON_FOLDER_OPEN,
        "grid" => &ICON_GRID,
        "help" => &ICON_HELP,
        "key" => &ICON_KEY,
        "layers" => &ICON_LAYERS,
        "link" => &ICON_LINK,
        "list" => &ICON_LIST,
        "loader" => &ICON_LOADER,
        "lock" => &ICON_LOCK,
        "minus" => &ICON_MINUS,
        "open" => &ICON_OPEN,
        "paperclip" => &ICON_PAPERCLIP,
        "plus" => &ICON_PLUS,
        "refresh" => &ICON_REFRESH,
        "save" => &ICON_SAVE,
        "search" => &ICON_SEARCH,
        "settings" => &ICON_SETTINGS,
        "sidebar" => &ICON_SIDEBAR,
        "slides" => &ICON_SLIDES,
        "sort" => &ICON_SORT,
        "star" => &ICON_STAR,
        "star_filled" => &ICON_STAR_FILLED,
        "trash" => &ICON_TRASH,
        "type" => &ICON_TYPE,
        "send" => &ICON_SEND,
        "upload" => &ICON_UPLOAD,
        "video" => &ICON_VIDEO,
        _ => &ICON_FILE,
    }
}
