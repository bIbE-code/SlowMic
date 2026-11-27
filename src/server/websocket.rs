//! WebSocket fallback transport (TCP). Rides on the HTTP server via the
//! `/ws` upgrade route; carries the same PCM packets as WebTransport.

use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use tokio::time::{Instant, MissedTickBehavior};
use tracing::{info, warn};

use super::state::{acquire_connection_slot, AppState, ConnectionGuard};
use crate::audio::{self, MAX_SAMPLES_PER_PACKET, MAX_SAMPLE_RATE};
use crate::core::{ClientTransport, CoreEvent};

const WS_HEADER_SIZE: usize = 4;
const WS_MIN_MESSAGE_SIZE: usize = WS_HEADER_SIZE + 2;
const WS_MAX_MESSAGE_SIZE: usize = WS_HEADER_SIZE + MAX_SAMPLES_PER_PACKET * 2;

const WS_PING_INTERVAL: Duration = Duration::from_secs(5);
const WS_PONG_TIMEOUT: Duration = Duration::from_secs(15);

/// Return true when `data` matches the currently outstanding Ping ID and
/// arrived strictly before `sent_at + timeout`.
fn pong_matches(
    pending_ping: Option<(Instant, u64)>,
    data: &[u8],
    now: Instant,
    timeout: Duration,
) -> bool {
    match pending_ping {
        Some((sent_at, expected_id)) => {
            now < sent_at + timeout && data == expected_id.to_be_bytes().as_slice()
        }
        None => false,
    }
}

#[derive(Deserialize)]
pub(super) struct WsQuery {
    token: Option<String>,
    // Kept as a string and parsed leniently in the handler, so a malformed `sr`
    // never fails the upgrade — mirroring the WebTransport path's tolerant parsing.
    sr: Option<String>,
}

/// GET /ws?token=...&sr=... — WebSocket upgrade for fallback transport.
pub(super) async fn handle_ws_upgrade(
    ws: WebSocketUpgrade,
    Query(query): Query<WsQuery>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    State(state): State<AppState>,
) -> Response {
    // Parsed leniently: a non-numeric or out-of-range `sr` is ignored rather than
    // rejecting the whole upgrade (mirrors webtransport::parse_sample_rate).
    let sample_rate = query
        .sr
        .as_deref()
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|&sr| sr > 0 && sr <= MAX_SAMPLE_RATE);

    // Validate token (a missing one is rejected exactly like a wrong one).
    let authorized = {
        let guard = state.stream.session_token.lock();
        matches!(
            (guard.as_ref(), query.token.as_deref()),
            (Some(expected), Some(provided))
                if super::constant_time_eq(expected.as_bytes(), provided.as_bytes())
        )
    };
    if !authorized {
        // Same shape as the WebTransport rejection: the server-observed address
        // and the validated sample rate (absent if missing/invalid), never the
        // attempted token.
        warn!(
            authority = %addr,
            sample_rate,
            "WebSocket rejected: invalid or missing token"
        );
        return (StatusCode::UNAUTHORIZED, "Invalid or missing token").into_response();
    }

    // Only an authenticated client may change the shared source sample rate.
    if let Some(sr) = sample_rate {
        state.stream.source_sample_rate.store(sr, Ordering::Relaxed);
        info!(sample_rate = sr, "Client sample rate updated (WebSocket)");
    }

    // Cancel any existing stream to initiate instant handover, then subscribe to
    // the cancellation channel *before* acquiring the slot and upgrading. Doing it
    // here (rather than inside the connection task, which only starts once the
    // upgrade completes) mirrors the WebTransport path: a newer connection that
    // races in during slot acquisition or the upgrade handshake still cancels us,
    // because its cancel lands after this subscribe instead of in a blind window.
    let _ = state.stream.cancel_tx.send(());
    let cancel_rx = state.stream.cancel_tx.subscribe();

    // Enforce the single-connection limit (CAS with brief retries for handover).
    if !acquire_connection_slot(&state.stream.is_connected).await {
        return (StatusCode::CONFLICT, "Another client is already connected").into_response();
    }

    // Build the RAII guard now, before the upgrade. The `on_upgrade` callback
    // future can be dropped without ever running (e.g. the upgrade never
    // completes); moving the guard into it still releases the connection slot on
    // drop. Otherwise the slot would leak and lock out every future client until
    // the server restarts.
    let guard = ConnectionGuard::for_stream(&state.stream);
    ws.max_message_size(WS_MAX_MESSAGE_SIZE)
        .max_frame_size(WS_MAX_MESSAGE_SIZE)
        .on_upgrade(move |socket| handle_ws_connection(socket, addr, state, guard, cancel_rx))
}

/// Process an authenticated WebSocket connection.
///
/// `guard` is the RAII connection-slot guard acquired in `handle_ws_upgrade`.
/// Holding it for the session keeps the single-connection slot claimed and
/// releases it on any exit (completion, handover, or panic). `cancel_rx` is the
/// handover/shutdown subscription, also created in `handle_ws_upgrade` so no
/// cancellation can slip through between slot acquisition and the upgrade.
async fn handle_ws_connection(
    mut socket: WebSocket,
    remote_addr: SocketAddr,
    state: AppState,
    guard: ConnectionGuard,
    mut cancel_rx: tokio::sync::broadcast::Receiver<()>,
) {
    // is_connected is already true (set in handle_ws_upgrade).
    info!("WebSocket client connected (fallback mode)");

    let _guard = guard;
    state
        .stream
        .set_active_transport(Some(ClientTransport::WebSocket));

    // Stats are per session: reset so the reported counters reflect this stream.
    // The WebSocket transport is reliable TCP, so it never reports loss.
    state.stream.packets_received.store(0, Ordering::Relaxed);
    state.stream.packets_lost.store(0, Ordering::Relaxed);
    state.stream.emit_event(CoreEvent::ClientConnected {
        transport: ClientTransport::WebSocket,
        remote_addr: remote_addr.to_string(),
        sample_rate: state.stream.source_sample_rate.load(Ordering::Relaxed),
    });

    // Server-initiated heartbeat. The first Ping is sent after 5 seconds.
    let mut ping_interval =
        tokio::time::interval_at(Instant::now() + WS_PING_INTERVAL, WS_PING_INTERVAL);
    ping_interval.set_missed_tick_behavior(MissedTickBehavior::Delay);

    // Only one Ping may be outstanding at a time.
    // Its ID is echoed by the client in the corresponding Pong.
    let mut next_ping_id = 0u64;
    let mut pending_ping: Option<(Instant, u64)> = None;

    // Single reusable Pong timeout timer pinned outside the loop so active
    // audio packets never drop and recreate a Tokio Sleep on every iteration.
    let pong_timeout = tokio::time::sleep(Duration::ZERO);
    tokio::pin!(pong_timeout);

    enum WsEvent {
        Cancel,
        PingTick,
        PongTimeout,
        MessageClosed,
        Continue,
    }

    loop {
        let event = tokio::select! {
            cancel = cancel_rx.recv() => {
                if let Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) = cancel {
                    warn!(skipped = n, "Cancel channel lagged; ending session");
                }
                WsEvent::Cancel
            }

            msg = socket.recv() => {
                match msg {
                    Some(Ok(Message::Binary(data))) => {
                        if !(WS_MIN_MESSAGE_SIZE..=WS_MAX_MESSAGE_SIZE).contains(&data.len()) {
                            continue;
                        }

                        state.stream.packets_received.fetch_add(1, Ordering::Relaxed);
                        let (peak, rms) = audio::decode_into_ring_with_level(
                            &data[WS_HEADER_SIZE..],
                            &state.stream.ring,
                        );
                        state.stream.record_audio_level(peak, rms);
                        WsEvent::Continue
                    }

                    Some(Ok(Message::Pong(data))) => {
                        if pong_matches(pending_ping, data.as_ref(), Instant::now(), WS_PONG_TIMEOUT) {
                            pending_ping = None;
                        }

                        WsEvent::Continue
                    }

                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => {
                        WsEvent::MessageClosed
                    }

                    // Ping frames are automatically answered by Axum/Tungstenite.
                    // Other message types are not used by the audio protocol.
                    Some(Ok(_)) => WsEvent::Continue,
                }
            }

            _ = ping_interval.tick() => WsEvent::PingTick,

            _ = &mut pong_timeout, if pending_ping.is_some() => WsEvent::PongTimeout,
        };

        match event {
            WsEvent::Cancel => {
                info!("WebSocket session ended (handover or shutdown)");
                break;
            }

            WsEvent::MessageClosed => break,

            WsEvent::PingTick => {
                if pending_ping.is_none() {
                    next_ping_id = next_ping_id.wrapping_add(1);

                    let payload = next_ping_id.to_be_bytes().to_vec().into();

                    if let Err(err) = socket.send(Message::Ping(payload)).await {
                        warn!(error = %err, "Failed to send WebSocket Ping");
                        break;
                    }

                    let sent_at = Instant::now();
                    pending_ping = Some((sent_at, next_ping_id));
                    pong_timeout.as_mut().reset(sent_at + WS_PONG_TIMEOUT);
                }
            }

            WsEvent::PongTimeout => {
                warn!("WebSocket Pong timeout; disconnecting client");
                break;
            }

            WsEvent::Continue => {}
        }
    }

    let packets_received = state.stream.packets_received.load(Ordering::Relaxed);
    let packets_lost = state.stream.packets_lost.load(Ordering::Relaxed);
    state.stream.emit_event(CoreEvent::ClientDisconnected {
        transport: ClientTransport::WebSocket,
        packets_received,
        packets_lost,
    });
    info!("WebSocket client disconnected");
}

#[cfg(test)]
mod tests {
    use super::pong_matches;
    use std::time::Duration;
    use tokio::sync::mpsc;
    use tokio::time::Instant;

    #[test]
    fn pong_matches_validates_id_and_deadline() {
        let sent_at = Instant::now();
        let timeout = Duration::from_secs(15);
        let id = 42u64;
        let payload = id.to_be_bytes();

        // Matching payload strictly before deadline is accepted.
        assert!(pong_matches(
            Some((sent_at, id)),
            &payload,
            sent_at + Duration::from_secs(14),
            timeout,
        ));
        // Exact deadline boundary and beyond are rejected.
        assert!(!pong_matches(
            Some((sent_at, id)),
            &payload,
            sent_at + timeout,
            timeout,
        ));
        assert!(!pong_matches(
            Some((sent_at, id)),
            &payload,
            sent_at + timeout + Duration::from_millis(1),
            timeout,
        ));
        // Mismatched ID, wrong payload length, or no pending ping are rejected.
        assert!(!pong_matches(
            Some((sent_at, id)),
            &99u64.to_be_bytes(),
            sent_at + Duration::from_secs(1),
            timeout,
        ));
        assert!(!pong_matches(
            Some((sent_at, id)),
            &[0, 1, 2],
            sent_at + Duration::from_secs(1),
            timeout,
        ));
        assert!(!pong_matches(None, &payload, sent_at, timeout));
    }

    #[tokio::test]
    async fn reused_pong_timeout_survives_packets_and_resets_across_cycles() {
        enum Input {
            AudioPacket,
            SendPing(u64),
            RecvPong(Vec<u8>),
        }

        let timeout = Duration::from_millis(60);
        let (tx, mut rx) = mpsc::unbounded_channel();

        let driver = tokio::spawn(async move {
            let mut pending_ping: Option<(Instant, u64)> = None;
            let pong_timeout = tokio::time::sleep(Duration::ZERO);
            tokio::pin!(pong_timeout);

            let mut packets = 0u32;
            loop {
                tokio::select! {
                    msg = rx.recv() => match msg {
                        Some(Input::AudioPacket) => packets += 1,
                        Some(Input::SendPing(id)) => {
                            let sent_at = Instant::now();
                            pending_ping = Some((sent_at, id));
                            pong_timeout.as_mut().reset(sent_at + timeout);
                        }
                        Some(Input::RecvPong(data)) => {
                            if pong_matches(pending_ping, &data, Instant::now(), timeout) {
                                pending_ping = None;
                            }
                        }
                        None => return (false, packets),
                    },
                    _ = &mut pong_timeout, if pending_ping.is_some() => {
                        return (true, packets);
                    }
                }
            }
        });

        // With no pending ping, the initial Duration::ZERO sleep must not fire.
        tx.send(Input::AudioPacket).unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!driver.is_finished());

        // Cycle 1: send ping, interleave packets, reply with matching pong.
        tx.send(Input::SendPing(1)).unwrap();
        tx.send(Input::AudioPacket).unwrap();
        tokio::time::sleep(Duration::from_millis(15)).await;
        tx.send(Input::RecvPong(1u64.to_be_bytes().to_vec()))
            .unwrap();
        tx.send(Input::AudioPacket).unwrap();

        // Wait past Cycle 1's original deadline: must stay alive.
        tokio::time::sleep(Duration::from_millis(70)).await;
        assert!(!driver.is_finished());

        // Cycle 2: reset timer for ping #2, send wrong pong + audio packets -> must time out.
        tx.send(Input::SendPing(2)).unwrap();
        tx.send(Input::RecvPong(1u64.to_be_bytes().to_vec()))
            .unwrap();
        for _ in 0..3 {
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _ = tx.send(Input::AudioPacket);
        }

        let (timed_out, packets) = tokio::time::timeout(Duration::from_secs(1), driver)
            .await
            .expect("driver should time out promptly")
            .unwrap();
        assert!(timed_out, "mismatched pong must lead to PongTimeout");
        assert!(packets >= 3);
    }
}
