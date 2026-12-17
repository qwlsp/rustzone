//! Optional Tracy profiler instrumentation (`--features tracy`).
//!
//! When the `tracy` feature is disabled, every helper and macro compiles to a
//! zero-cost no-op so ordinary dev and release builds pay no runtime or binary
//! size cost.

#[cfg(feature = "tracy")]
pub use tracy_client;

#[cfg(feature = "tracy")]
tracy_client::register_demangler!();

/// Start the Tracy client and name the main thread.
///
/// Safe to call more than once (and safe to call from tests).
#[cfg(feature = "tracy")]
pub fn init() {
    let client = tracy_client::Client::start();
    client.set_thread_name("main");
}

#[cfg(not(feature = "tracy"))]
#[inline(always)]
pub fn init() {}

/// Mark the end of a UI frame in Tracy.
#[cfg(feature = "tracy")]
#[inline(always)]
pub fn frame_mark() {
    if tracy_client::Client::is_running() {
        tracy_client::frame_mark();
    }
}

#[cfg(not(feature = "tracy"))]
#[inline(always)]
pub fn frame_mark() {}

/// Emit a timestamped log message on Tracy's timeline.
#[cfg(feature = "tracy")]
#[inline(always)]
pub fn message(text: &str) {
    if let Some(client) = tracy_client::Client::running() {
        client.message(text, 0);
    }
}

#[cfg(not(feature = "tracy"))]
#[inline(always)]
pub fn message(_text: &str) {}

/// Name the current thread in Tracy's timeline.
#[cfg(feature = "tracy")]
#[inline(always)]
pub fn set_thread_name(name: &str) {
    if let Some(client) = tracy_client::Client::running() {
        client.set_thread_name(name);
    }
}

#[cfg(not(feature = "tracy"))]
#[inline(always)]
pub fn set_thread_name(_name: &str) {}

/// Create a scoped Tracy zone (`let _span = crate::prof_span!("name");`).
///
/// Compiles away completely when `tracy` is not enabled.
#[cfg(feature = "tracy")]
#[macro_export]
macro_rules! prof_span {
    ($name:literal) => {
        $crate::prof::tracy_client::Client::running()
            .map(|_| $crate::prof::tracy_client::span!($name))
    };
}

#[cfg(not(feature = "tracy"))]
#[macro_export]
macro_rules! prof_span {
    ($name:literal) => {
        ()
    };
}
