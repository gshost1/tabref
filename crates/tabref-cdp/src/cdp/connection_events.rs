use tabref_core::{AppError, Deadline};

use super::cdp_event::CdpEvent;
use super::connection::CdpConnection;

const POLL_LIMIT: usize = 4096;

impl CdpConnection {
    /// Returns the first event, buffered or newly read, that `matches`,
    /// leaving every other buffered event in place.
    pub fn wait_for_event(
        &mut self,
        mut matches: impl FnMut(&CdpEvent) -> bool,
        deadline: Deadline,
    ) -> Result<CdpEvent, AppError> {
        if let Some(event) = self.events.take_first(&mut matches) {
            return Ok(event);
        }
        loop {
            let text = self.receive_text(deadline)?;
            if let Some(event) = self.route(&text, deadline)? {
                if matches(&event) {
                    return Ok(event);
                }
                self.events.push(event);
            }
        }
    }

    /// Reads, without blocking, every frame the browser already sent, so
    /// detaches, dialogs and late replies are accounted for before the next
    /// command. A closed connection is an error, and [`is_closed`](Self::is_closed)
    /// says so from then on.
    pub fn poll_pending(&mut self, deadline: Deadline) -> Result<(), AppError> {
        for _ in 0..POLL_LIMIT {
            let polled = self.transport.poll_text();
            let text = match polled {
                Ok(Some(text)) => text,
                Ok(None) => return Ok(()),
                Err(error) => return Err(self.note_failure(error)),
            };
            if let Some(event) = self.route(&text, deadline)? {
                self.events.push(event);
            }
        }
        Ok(())
    }

    /// Whether the transport failed or the connection must be retired
    /// after the current command because cleanup could not be sent.
    pub fn is_closed(&self) -> bool {
        self.health.closed
    }

    /// Whether the browser announced `session_id` as detached.
    pub fn is_session_detached(&self, session_id: &str) -> bool {
        self.ledger.is_detached(session_id)
    }

    /// Drains every buffered event.
    pub fn take_events(&mut self) -> Vec<CdpEvent> {
        self.events.take_all()
    }

    /// Removes and returns, in arrival order, every buffered event that
    /// `matches`, leaving the rest buffered.
    pub fn drain_events(&mut self, matches: impl FnMut(&CdpEvent) -> bool) -> Vec<CdpEvent> {
        self.events.drain(matches)
    }

    /// Discards buffered events that `matches`.
    pub fn discard_events(&mut self, matches: impl FnMut(&CdpEvent) -> bool) {
        self.events.discard(matches);
    }

    /// How many events were discarded because the buffer was full.
    pub fn dropped_event_count(&self) -> u64 {
        self.events.dropped()
    }
}
