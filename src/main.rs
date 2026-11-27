mod app;
mod audio;
mod server;
mod tls;
mod update_check;

#[tokio::main]
async fn main() {
    if let Err(e) = app::run().await {
        use std::io::IsTerminal;
        // Print the full error chain so the cause is visible even when the app
        // was double-clicked (where the console closes the instant we exit).
        eprintln!("\nError: {e:?}");
        // Pause only when double-clicked AND attached to a real terminal, so we
        // never block in a piped / CI / non-interactive context.
        if launched_by_double_click() && std::io::stdin().is_terminal() {
            pause_before_exit();
        }
        std::process::exit(1);
    }
}

/// Best-effort detection of whether the app was launched by double-clicking
/// (rather than from an existing terminal). Used to keep the window open on a
/// startup error so the user can read it.
#[cfg(windows)]
fn launched_by_double_click() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetConsoleProcessList(lpdwProcessList: *mut u32, dwProcessCount: u32) -> u32;
    }
    let mut buffer = [0u32; 2];
    // SAFETY: GetConsoleProcessList writes up to `buffer.len()` entries into the
    // valid stack buffer and returns the number of processes on the console.
    let count = unsafe { GetConsoleProcessList(buffer.as_mut_ptr(), buffer.len() as u32) };
    // Only our own process is attached -> the console was created just for us.
    count <= 1
}

#[cfg(not(windows))]
fn launched_by_double_click() -> bool {
    false
}

/// Wait for the user to press Enter, so a console window created just for this
/// process doesn't vanish before an error message can be read.
fn pause_before_exit() {
    use std::io::Write;
    print!("\nPress Enter to exit...");
    let _ = std::io::stdout().flush();
    let mut buf = String::new();
    let _ = std::io::stdin().read_line(&mut buf);
}
