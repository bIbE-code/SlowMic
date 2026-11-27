//! Temporary terminal application adapter.
//!
//! Parses CLI arguments, loads persistent YAML configuration with CLI
//! overrides (`defaults < YAML < CLI`), configures terminal logging (shared
//! with Core's log ring buffer), renders localized pairing instructions and
//! QR code to stdout, and forwards Ctrl+C to `CoreHandle::request_shutdown()`.
//! All server, audio, and runtime lifecycle ownership lives in `crate::core`.

use std::path::PathBuf;

use clap::Parser;
use tracing::{info, warn};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

use quicmic::core::{
    self, CliOverrides, ConfigStore, CoreHandle, CoreLogBuffer, CoreRuntime, Localizer,
};

/// QuicMic — Turn any device with a microphone and a web browser into a wireless PC microphone.
#[derive(Parser)]
#[command(name = "quicmic", version, about)]
struct Cli {
    /// Port for both HTTPS (TCP) and WebTransport (UDP).
    /// Defaults to the YAML value or 8443.
    #[arg(short, long, env = "QUICMIC_PORT")]
    port: Option<u16>,

    /// Audio output device name (substring match, case-insensitive).
    /// Defaults to the YAML value or platform default ("CABLE Input" on Windows, "BlackHole" on macOS).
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
    /// Mirrors the web UI slider; overrides the YAML value for this run.
    #[arg(long, allow_hyphen_values = true)]
    noise_gate: Option<f32>,

    /// Initial audio gain as a linear multiplier (1.0 = unity, range 0.1–6.3).
    /// Overrides the YAML value for this run.
    #[arg(long)]
    gain: Option<f32>,

    /// Initial latency-recovery threshold in milliseconds (50-500).
    /// Overrides the YAML value for this run.
    #[arg(long)]
    latency_threshold: Option<u32>,

    /// Path to a persistent YAML configuration file.
    /// Defaults to the OS configuration path (%APPDATA%\QuicMic\config.yaml or
    /// ~/Library/Application Support/QuicMic/config.yaml).
    #[arg(long, env = "QUICMIC_CONFIG")]
    config: Option<PathBuf>,

    /// Display language override (`en` or `ko`). Overrides the YAML value for this run.
    #[arg(long, env = "QUICMIC_LANG")]
    lang: Option<String>,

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

    let store = match cli.config {
        Some(path) => ConfigStore::new(path),
        None => ConfigStore::default_store()?,
    };

    let load_result = match store.load_or_default() {
        Ok(res) => res,
        Err(err) => {
            let err_loc = Localizer::with_fallback(cli.lang.as_deref().unwrap_or("en"));
            eprintln!(
                "{}",
                err_loc.t_with(
                    "errors.config.load_failed",
                    &[
                        ("path", &store.path().display().to_string()),
                        ("reason", &err.to_string()),
                    ],
                )
            );
            return Err(err.into());
        }
    };

    if !load_result.unknown_fields.is_empty() {
        warn!(
            fields = ?load_result.unknown_fields,
            path = %load_result.path.display(),
            "Unknown fields in configuration file were ignored"
        );
    }

    let effective_lang = cli
        .lang
        .as_deref()
        .unwrap_or(&load_result.config.appearance.language);
    let cli_localizer = Localizer::new(effective_lang)?;

    if cli.list_devices {
        let devices = core::list_output_devices();
        if devices.is_empty() {
            println!("{}", cli_localizer.t("audio.devices.none_found"));
        } else {
            println!("{}", cli_localizer.t("audio.devices.available_header"));
            for (i, name) in devices.iter().enumerate() {
                println!("  [{}] {}", i, name);
            }
        }
        return Ok(());
    }

    set_terminal_title(&cli_localizer.t("app.name"));

    // List audio devices in the terminal log before starting Core.
    let devices = core::list_output_devices();
    info!("Available audio output devices:");
    for (i, name) in devices.iter().enumerate() {
        info!("  [{}] {}", i, name);
    }

    let overrides = CliOverrides {
        port: cli.port,
        device: cli.device,
        ip: cli.ip,
        pin: cli.pin,
        dump_certs: cli.dump_certs,
        noise_gate_db: cli.noise_gate,
        gain: cli.gain,
        latency_threshold_ms: cli.latency_threshold,
        no_update_check: cli.no_update_check,
        language: cli.lang,
    };
    let config = core::resolve_core_config(&load_result.config, &overrides, Some(log_buffer))?;

    let runtime = CoreRuntime::start(config).await?;
    let handle = runtime.handle();

    // Render the pairing banner and QR code using Core's state snapshot and translations.
    let snapshot = handle.snapshot();
    print_banner(
        &handle,
        &snapshot.url,
        &snapshot.pairing_pin,
        &snapshot.cert_hash_base64,
    );
    if let Err(e) = qr2term::print_qr(&snapshot.qr_payload) {
        let msg = handle.translate_with(
            "notifications.qr.unavailable",
            &[("reason", &e.to_string())],
        );
        info!("{}", msg);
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

/// Approximate terminal column width so CJK/Hangul banner lines align with ASCII.
fn display_width(text: &str) -> usize {
    text.chars().map(char_display_width).sum()
}

fn char_display_width(ch: char) -> usize {
    match ch as u32 {
        0x1100..=0x115F
        | 0x2E80..=0xA4CF
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE10..=0xFE19
        | 0xFE30..=0xFE6F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6 => 2,
        _ => 1,
    }
}

fn pad_right_columns(text: &str, target_cols: usize) -> String {
    let width = display_width(text);
    if width >= target_cols {
        text.to_string()
    } else {
        format!("{}{}", text, " ".repeat(target_cols - width))
    }
}

fn print_banner(handle: &CoreHandle, url: &str, pin: &str, cert_hash: &str) {
    let version = format!(
        "{} v{}",
        handle.translate("app.name"),
        env!("CARGO_PKG_VERSION")
    );
    let cert_prefix = if cert_hash.len() >= 20 {
        &cert_hash[..20]
    } else {
        cert_hash
    };

    let url_label = format!("{}:", handle.translate("app.banner.url_label"));
    let pin_label = format!("{}:", handle.translate("app.banner.pin_label"));
    let cert_label = format!("{}:", handle.translate("app.banner.cert_label"));
    let label_cols = [
        display_width(&url_label),
        display_width(&pin_label),
        display_width(&cert_label),
    ]
    .into_iter()
    .max()
    .unwrap_or(14)
        + 1;

    let step_title = handle.translate("connection.setup.title");
    let step_qr = handle.translate("connection.setup.step_scan_qr");
    let step_url = handle.translate_with("connection.setup.step_open_url", &[("url", url)]);
    let step_pin = handle.translate_with("connection.setup.step_enter_pin", &[("pin", pin)]);

    // Inner box width scales slightly if a longer localized line requires it.
    let min_inner = 57usize;
    let url_row = format!("{} {}", pad_right_columns(&url_label, label_cols), url);
    let pin_row = format!("{} {}", pad_right_columns(&pin_label, label_cols), pin);
    let cert_row = format!(
        "{} {}",
        pad_right_columns(&cert_label, label_cols),
        cert_prefix
    );

    let max_step_w = [
        display_width(&step_title),
        display_width(&step_qr),
        display_width(&step_url),
        display_width(&step_pin),
    ]
    .into_iter()
    .max()
    .unwrap_or(0)
        + 4;
    let max_row_w = [
        display_width(&version),
        display_width(&url_row),
        display_width(&pin_row),
        display_width(&cert_row),
        max_step_w,
    ]
    .into_iter()
    .max()
    .unwrap_or(min_inner);
    let inner_w = min_inner.max(max_row_w);
    let outer_w = inner_w + 2;

    let row = |s: &str| println!("║ {} ║", pad_right_columns(s, inner_w));
    let step = |s: &str| println!("║ │ {} │ ║", pad_right_columns(s, inner_w - 4));

    println!();
    println!("╔{}╗", "═".repeat(outer_w));
    row(&version);
    row("");
    row(&url_row);
    row(&pin_row);
    row(&cert_row);
    row("");
    println!("║ ┌{}┐ ║", "─".repeat(inner_w - 2));
    step(&step_title);
    step(&step_qr);
    step(&step_url);
    step(&step_pin);
    println!("║ └{}┘ ║", "─".repeat(inner_w - 2));
    println!("╚{}╝", "═".repeat(outer_w));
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
        // OSC 0 sets the window title in Terminal.app, iTerm2, and other macOS terminals.
        print!("\x1b]0;{title}\x07");
        let _ = std::io::stdout().flush();
    }
}
