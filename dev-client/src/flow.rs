//! Flow control per exchange (keep in sync with `system/backend/src/tunnels/flow.rs`).
//!
//! Each side may have at most [`WINDOW`] bytes of an exchange's data on its way to the other side,
//! per direction. The receiver gives credit back (`window`) as its consumer, the browser or the
//! app, takes the bytes. So the read loops never wait for a consumer, and an exchange nobody reads
//! (a stalled download, an app reading an upload slowly) holds up only itself.

use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::sync::Semaphore;

/// The bytes of an exchange that may be in flight towards one side.
pub const WINDOW: usize = 256 * 1024;
/// Data frames are at most this big, so exchanges take turns on the socket.
pub const MAX_FRAME: usize = 16 * 1024;

/// Credit for sending one exchange's data: how many bytes the other side still accepts.
pub struct Credit(Semaphore);

impl Credit {
    pub fn new() -> Self {
        Self(Semaphore::new(WINDOW))
    }

    /// The other side took `bytes` of its window back.
    pub fn grant(&self, bytes: u32) {
        self.0.add_permits((bytes as usize).min(WINDOW));
    }

    /// Waits for credit and takes up to `max` bytes of it. `None` once the exchange is over.
    /// Only one task takes from an exchange's credit.
    pub async fn take(&self, max: usize) -> Option<usize> {
        self.0.acquire().await.ok()?.forget();
        let more = self.0.available_permits().min(max - 1);
        if more > 0 {
            self.0.try_acquire_many(more as u32).ok()?.forget();
        }
        Some(1 + more)
    }

    /// Wakes a sender waiting for credit that won't come.
    // The dev client aborts an exchange's task instead.
    #[allow(dead_code)]
    pub fn close(&self) {
        self.0.close();
    }
}

/// One exchange's received data: what its consumer hasn't taken yet, and the credit to give back.
#[derive(Default)]
pub struct Inbox {
    /// Received and not yet given back as credit.
    held: AtomicUsize,
    /// Taken by the consumer and not yet given back.
    taken: AtomicUsize,
}

impl Inbox {
    /// Data arrived. False if the other side sent more than its window.
    pub fn receive(&self, bytes: usize) -> bool {
        self.held.fetch_add(bytes, Ordering::SeqCst) + bytes <= WINDOW
    }

    /// The consumer took `bytes`. Returns the credit to give back, once there's enough of it to be
    /// worth a message. Only one task consumes an exchange's data.
    pub fn consume(&self, bytes: usize) -> Option<u32> {
        let taken = self.taken.fetch_add(bytes, Ordering::SeqCst) + bytes;
        if taken < WINDOW / 2 {
            return None;
        }
        self.taken.fetch_sub(taken, Ordering::SeqCst);
        self.held.fetch_sub(taken, Ordering::SeqCst);
        Some(taken as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn credit_is_taken_up_to_the_window() {
        let credit = Credit::new();
        let mut sent = 0;
        while sent < WINDOW {
            sent += credit.take(MAX_FRAME).await.unwrap();
        }
        assert_eq!(sent, WINDOW);
        let waiting = tokio::time::timeout(std::time::Duration::from_millis(20), credit.take(10));
        assert!(waiting.await.is_err(), "took credit past the window");
        credit.grant(100);
        assert_eq!(credit.take(MAX_FRAME).await, Some(100));
        credit.close();
        assert_eq!(credit.take(MAX_FRAME).await, None);
    }

    #[test]
    fn inbox_gives_credit_back_in_batches() {
        let inbox = Inbox::default();
        assert!(inbox.receive(WINDOW));
        assert!(!Inbox::default().receive(WINDOW + 1));
        assert_eq!(inbox.consume(WINDOW / 4), None);
        assert_eq!(inbox.consume(WINDOW / 4), Some((WINDOW / 2) as u32));
        // Half the window is free again.
        assert!(inbox.receive(WINDOW / 2));
        assert!(!inbox.receive(1));
    }
}
