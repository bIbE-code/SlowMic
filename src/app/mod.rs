//! Temporary terminal application adapter.
//!
//! Parses CLI arguments, configures terminal logging (shared with Core's log
//! ring buffer), renders the pairing banner and QR code to stdout, and forwards
//! Ctrl+C to `CoreHandle::request_shutdown()`. All server, audio, and runtime
//! lifecycle ownership lives in `crate::core`.

use clap::Parser;
use tracing::info;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

use quicmic::core::{self, CoreConfig, CoreLogBuffer, CoreRuntime};

/// QuicMic — Turn any device with a microphone and a web browser into a wireless PC microphone.
#[derive(Parser)]
#[command(name = "quicmic", version, about)]
struct Cli {
    /// Port for both HTTPS (TCP) and WebTransport (UDP).
    #[arg(short, long, default_value = "8443", env = "QUICMIC_PORT")]
    port: u16,

    /// Audio output device name (substring match, case-insensitive).
    /// Defaults to "CABLE Input" (Windows), "BlackHole" (macOS), or "VirtualQuicMic" (Linux).
    #[arg(short, long, env = "QUICMIC_DEVICE")]
    device: Option<String>,

    /// Override the auto-detected LAN IP address. Accepts a bare or bracketed IPv6
    /// literal (e.g. `fe80::1` or `[fe80::1]`).
    #[arg(long)]
    ip: Option<String>,

    /// Set a custom 6-digit pairing PIN (auto-generated if omitted).
    #[arg(long)]
    pin: Option<String>,

    /// Dump TLS certificates to the certs/ directory for debugging.
    #[arg(long)]
    dump_certs: bool,

    /// Initial noise gate threshold in dB: -100 = Off, 0 = max (default -50).
    /// Mirrors the web UI slider; can be adjusted at runtime from the phone.
    #[arg(long, default_value = "-50", allow_hyphen_values = true)]
    noise_gate: f32,

    /// Initial audio gain as a linear multiplier (1.0 = unity, range 0.1–6.3).
    /// The web UI shows it as perceived loudness (e.g. 2.0 ≈ 150%, 3.16 = 200%)
    /// and can adjust it at runtime.
    #[arg(long, default_value = "1.0")]
    gain: f32,

    /// Initial latency-recovery threshold in milliseconds (50-500; lower = less
    /// delay, higher = fewer skips). When the output buffer grows past this, the
    /// oldest audio is skipped to catch up. A legacy `0` ("off") means 500.
    /// Can be adjusted at runtime via the web UI.
    #[arg(long, default_value = "150")]
    latency_threshold: u32,

    /// List available audio output devices and exit.
    #[arg(long)]
    list_devices: bool,

    /// Disable the startup check for a newer release on GitHub.
    #[arg(long, env = "QUICMIC_NO_UPDATE_CHECK")]
    no_update_check: bool,
}

pub(crate) async fn run() -> anyhow::Result<()> {
    // Share a bounded log buffer with Core while still formatting logs to stdout
    // for the temporary terminal interface.
    let log_buffer = CoreLogBuffer::default();
    let env_filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::registry()
        .with(env_filter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(false)
                .compact(),
        )
        .with(log_buffer.layer())
        .init();

    let cli = Cli::parse();

    if cli.list_devices {
        println!("Available audio output devices:");
        for (i, name) in core::list_output_devices().iter().enumerate() {
            println!("  [{}] {}", i, name);
        }
        return Ok(());
    }

    set_terminal_title("QuicMic");

    let ip = match &cli.ip {
        Some(raw) => Some(core::parse_ip_arg(raw)?),
        None => None,
    };

    // List audio devices in the terminal log before starting Core.
    let devices = core::list_output_devices();
    info!("Available audio output devices:");
    for (i, name) in devices.iter().enumerate() {
        info!("  [{}] {}", i, name);
    }

    let config = CoreConfig {
        port: cli.port,
        device: cli.device,
        ip,
        pin: cli.pin,
        dump_certs: cli.dump_certs,
        noise_gate_db: cli.noise_gate,
        gain: cli.gain,
        latency_threshold_ms: cli.latency_threshold,
        enable_update_check: !cli.no_update_check,
        log_buffer: Some(log_buffer),
    };

    let runtime = CoreRuntime::start(config).await?;
    let handle = runtime.handle();

    // Render the pairing banner and QR code from Core's state snapshot.
    let snapshot = handle.snapshot();
    print_banner(
        &snapshot.url,
        &snapshot.pairing_pin,
        &snapshot.cert_hash_base64,
    );
    if let Err(e) = qr2term::print_qr(&snapshot.qr_payload) {
        info!("Could not print QR code: {}", e);
    }

    // Forward Ctrl+C to Core's UI-independent graceful shutdown trigger, while
    // also exiting promptly if Core stops due to an unexpected server failure.
    let mut wait_fut = std::pin::pin!(runtime.wait());
    tokio::select! {
        res = &mut wait_fut => res,
        _ = tokio::signal::ctrl_c() => {
            handle.request_shutdown();
            wait_fut.await
        }
    }
}

fn print_banner(url: &str, pin: &str, cert_hash: &str) {
    let version = format!("QuicMic v{}", env!("CARGO_PKG_VERSION"));
    let cert_prefix = if cert_hash.len() >= 20 {
        &cert_hash[..20]
    } else {
        cert_hash
    };

    // Every row is padded to a fixed inner width so the borders always line up,
    // regardless of the URL / PIN / hash lengths.
    const W: usize = 59;
    let row = |s: &str| println!("║ {:<width$} ║", s, width = W - 2);
    let step = |s: &str| println!("║ │ {:<width$} │ ║", s, width = W - 6);

    println!();
    println!("╔{}╗", "═".repeat(W));
    row(&version);
    row("");
    row(&format!("URL:          {}", url));
    row(&format!("Pairing PIN:  {}", pin));
    row(&format!("Cert SHA-256: {}", cert_prefix));
    row("");
    println!("║ ┌{}┐ ║", "─".repeat(W - 4));
    step("Setup instructions:");
    step("1. Scan the QR code below with your phone camera");
    step(&format!("2. Or open: {}", url));
    step(&format!("   and enter PIN: {}", pin));
    println!("║ └{}┘ ║", "─".repeat(W - 4));
    println!("╚{}╝", "═".repeat(W));
    println!();
}

/// Set the terminal window title, best-effort and cross-platform.
fn set_terminal_title(title: &str) {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;

        // `SetConsoleTitleW` (kernel32, already linked by std) sets the title in
        // cmd, PowerShell, conhost, and Windows Terminal without needing virtual
        // terminal processing to be enabled.
        #[link(name = "kernel32")]
        extern "system" {
            fn SetConsoleTitleW(title: *const u16) -> i32;
        }

        let wide: Vec<u16> = OsStr::new(title)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `wide` is a valid NUL-terminated UTF-16 buffer that outlives the call.
        unsafe {
            SetConsoleTitleW(wide.as_ptr());
        }
    }
    #[cfg(not(windows))]
    {
        use std::io::Write;
        // OSC 0 sets the window title in xterm, GNOME Terminal, Terminal.app,
        // iTerm2, and most other terminals.
        print!("\x1b]0;{title}\x07");
        let _ = std::io::stdout().flush();
    }
}
