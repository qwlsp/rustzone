#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

#[cfg(feature = "tracy-alloc")]
#[global_allocator]
static GLOBAL: rustzone::prof::tracy_client::ProfiledAllocator<std::alloc::System> =
    rustzone::prof::tracy_client::ProfiledAllocator::new(std::alloc::System, 32);

fn main() -> anyhow::Result<()> {
    #[cfg(all(target_os = "windows", not(debug_assertions)))]
    if std::env::args_os().nth(1).is_some() {
        unsafe {
            // Re-attach to the parent console when launched from cmd/PowerShell so CLI flags print normally.
            windows_sys::Win32::System::Console::AttachConsole(
                windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS,
            );
        }
    }

    rustzone::main_desktop()
}
