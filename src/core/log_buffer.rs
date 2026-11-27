//! Bounded in-memory log ring buffer and `tracing_subscriber::Layer`.
//!
//! Keeps recent structured log entries accessible to any UI adapter via
//! `CoreHandle::recent_logs()` and optionally forwards new entries onto the
//! Core event broadcast channel without depending on stdout or a terminal.

use std::collections::VecDeque;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use tokio::sync::broadcast;
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::layer::Context;
use tracing_subscriber::Layer;

use super::events::{CoreEvent, CoreLogEntry, CoreLogLevel};

/// Default number of recent log entries retained in memory for UI retrieval.
pub const DEFAULT_LOG_CAPACITY: usize = 256;

struct LogBufferInner {
    capacity: usize,
    entries: Mutex<VecDeque<CoreLogEntry>>,
    next_id: AtomicU64,
    event_tx: Mutex<Option<broadcast::Sender<CoreEvent>>>,
}

/// Thread-safe bounded ring buffer of structured Core log entries.
#[derive(Clone)]
pub struct CoreLogBuffer {
    inner: Arc<LogBufferInner>,
}

impl fmt::Debug for CoreLogBuffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CoreLogBuffer")
            .field("capacity", &self.inner.capacity)
            .field("len", &self.inner.entries.lock().len())
            .finish()
    }
}

impl Default for CoreLogBuffer {
    fn default() -> Self {
        Self::new(DEFAULT_LOG_CAPACITY)
    }
}

impl CoreLogBuffer {
    /// Create a log buffer retaining up to `capacity` most recent entries.
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            inner: Arc::new(LogBufferInner {
                capacity,
                entries: Mutex::new(VecDeque::with_capacity(capacity)),
                next_id: AtomicU64::new(1),
                event_tx: Mutex::new(None),
            }),
        }
    }

    /// Attach Core's event broadcast channel so new log entries are also pushed
    /// live to UI subscribers.
    pub(crate) fn attach_event_sender(&self, tx: broadcast::Sender<CoreEvent>) {
        *self.inner.event_tx.lock() = Some(tx);
    }

    /// Detach the event broadcast channel (used during Core shutdown).
    pub(crate) fn detach_event_sender(&self) {
        *self.inner.event_tx.lock() = None;
    }

    /// Append a log entry, evicting the oldest one if at capacity, and forward
    /// it to any attached Core event subscribers.
    pub fn push(&self, level: CoreLogLevel, target: String, message: String) -> CoreLogEntry {
        let timestamp_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let entry = CoreLogEntry {
            id: self.inner.next_id.fetch_add(1, Ordering::Relaxed),
            timestamp_ms,
            level,
            target,
            message,
        };

        {
            let mut entries = self.inner.entries.lock();
            if entries.len() >= self.inner.capacity {
                entries.pop_front();
            }
            entries.push_back(entry.clone());
        }

        // Clone the sender under a short synchronous lock and send outside it.
        let tx = self.inner.event_tx.lock().clone();
        if let Some(tx) = tx {
            let _ = tx.send(CoreEvent::Log {
                entry: entry.clone(),
            });
        }

        entry
    }

    /// Return recent log entries in chronological order (oldest to newest).
    /// When `limit` is `Some(n)`, returns at most the last `n` entries.
    pub fn recent(&self, limit: Option<usize>) -> Vec<CoreLogEntry> {
        let entries = self.inner.entries.lock();
        match limit {
            Some(0) => Vec::new(),
            Some(n) if n < entries.len() => {
                entries.iter().skip(entries.len() - n).cloned().collect()
            }
            _ => entries.iter().cloned().collect(),
        }
    }

    /// Create a `tracing_subscriber::Layer` that records events into this buffer.
    pub fn layer(&self) -> CoreLogLayer {
        CoreLogLayer {
            buffer: self.clone(),
        }
    }
}

/// `tracing_subscriber::Layer` that captures formatted tracing events into a
/// `CoreLogBuffer` so Core exposes logs without owning stdout.
pub struct CoreLogLayer {
    buffer: CoreLogBuffer,
}

#[derive(Default)]
struct MessageVisitor {
    message: Option<String>,
    fields: Vec<String>,
}

impl Visit for MessageVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if field.name() == "message" {
            self.message = Some(format!("{value:?}"));
        } else {
            self.fields.push(format!("{}={:?}", field.name(), value));
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = Some(value.to_string());
        } else {
            self.fields.push(format!("{}={}", field.name(), value));
        }
    }
}

impl<S: Subscriber> Layer<S> for CoreLogLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let meta = event.metadata();
        let level = match *meta.level() {
            Level::ERROR => CoreLogLevel::Error,
            Level::WARN => CoreLogLevel::Warn,
            Level::INFO => CoreLogLevel::Info,
            Level::DEBUG => CoreLogLevel::Debug,
            Level::TRACE => CoreLogLevel::Trace,
        };

        let mut visitor = MessageVisitor::default();
        event.record(&mut visitor);

        let message = match (visitor.message, visitor.fields.is_empty()) {
            (Some(msg), true) => msg,
            (Some(msg), false) => format!("{msg} ({})", visitor.fields.join(", ")),
            (None, false) => visitor.fields.join(", "),
            (None, true) => String::new(),
        };

        self.buffer.push(level, meta.target().to_string(), message);
    }
}

#[cfg(test)]
mod tests {
    use super::CoreLogBuffer;
    use crate::core::events::{CoreEvent, CoreLogLevel};
    use tokio::sync::broadcast;

    #[test]
    fn log_buffer_evicts_oldest_and_respects_limit() {
        let buf = CoreLogBuffer::new(3);
        buf.push(CoreLogLevel::Info, "test".into(), "one".into());
        buf.push(CoreLogLevel::Warn, "test".into(), "two".into());
        buf.push(CoreLogLevel::Error, "test".into(), "three".into());
        buf.push(CoreLogLevel::Info, "test".into(), "four".into());

        let all = buf.recent(None);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].message, "two");
        assert_eq!(all[1].message, "three");
        assert_eq!(all[2].message, "four");

        let last_two = buf.recent(Some(2));
        assert_eq!(last_two.len(), 2);
        assert_eq!(last_two[0].message, "three");
        assert_eq!(last_two[1].message, "four");

        assert!(buf.recent(Some(0)).is_empty());
    }

    #[test]
    fn log_buffer_forwards_entries_to_attached_event_channel() {
        let buf = CoreLogBuffer::new(8);
        let (tx, mut rx) = broadcast::channel(8);
        buf.attach_event_sender(tx);

        let pushed = buf.push(CoreLogLevel::Warn, "quicmic::server".into(), "hello".into());
        match rx.try_recv().unwrap() {
            CoreEvent::Log { entry } => assert_eq!(entry, pushed),
            other => panic!("expected CoreEvent::Log, got {other:?}"),
        }

        buf.detach_event_sender();
        buf.push(CoreLogLevel::Info, "quicmic::server".into(), "after".into());
        assert!(rx.try_recv().is_err());
    }
}
