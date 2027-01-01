//! Notification accounting shared by the application and render stacks.
//! The wake signal is binary. A synchronous request can join pending work
//! until a scheduling point. Async redraws can replace it until painting starts.
#[derive(Clone, Copy, Default)]
pub struct Paint {
    pub requested: u32,
    pub completed: u32,
    waiting: Option<u32>,
    accepted: Option<u32>,
    started: u32,
}

impl Paint {
    pub const fn new() -> Self {
        Self {
            requested: 0,
            completed: 0,
            waiting: None,
            accepted: None,
            started: 0,
        }
    }
    pub fn request(&mut self, wait: bool) {
        self.requested = self.requested.wrapping_add(1);
        if wait {
            assert!(self.waiting.replace(self.requested).is_none());
        } else if self.waiting.is_none() {
            // A deferred redraw at the end of the same input frame still
            // describes the newest scene, even after intervening I/O.
            self.accepted = None;
        }
    }
    pub fn accept(&mut self) {
        if self.requested != self.started && self.accepted.is_none() {
            self.accepted = Some(self.requested);
        }
    }
    pub fn begin(&mut self) -> Option<u32> {
        self.accept();
        self.started = self.accepted.take()?;
        Some(self.started)
    }
    /// Return whether to wake a synchronous requester and whether another
    /// batch was posted while this one was in flight.
    pub fn finish(&mut self, ticket: u32) -> (bool, bool) {
        self.completed = ticket;
        let wake = self
            .waiting
            .is_some_and(|target| ticket.wrapping_sub(target) < 1 << 31);
        if wake {
            self.waiting = None;
        }
        (wake, self.completed != self.requested)
    }
}

#[cfg(test)]
mod tests {
    use super::Paint;

    #[test]
    fn immediate_and_synchronous_requests_share_a_batch() {
        let mut paints = Paint::new();
        paints.request(false);
        paints.request(true);
        assert_eq!(paints.begin(), Some(2));
        assert_eq!(paints.finish(2), (true, false));
        assert_eq!(paints.begin(), None);
    }

    #[test]
    fn later_async_request_replaces_an_unstarted_paint() {
        let mut paints = Paint::new();
        paints.request(false);
        paints.accept();
        paints.request(false);
        assert_eq!(paints.begin(), Some(2));
        assert_eq!(paints.finish(2), (false, false));
        assert_eq!(paints.begin(), None);
    }

    #[test]
    fn request_after_accept_does_not_wake_early() {
        let mut paints = Paint::new();
        paints.request(false);
        paints.accept();
        paints.request(true);
        assert_eq!(paints.begin(), Some(1));
        assert_eq!(paints.finish(1), (false, true));
        assert_eq!(paints.begin(), Some(2));
        assert_eq!(paints.finish(2), (true, false));
    }

    #[test]
    fn request_during_render_across_wrap() {
        let mut paints = Paint {
            requested: u32::MAX - 1,
            ..Paint::new()
        };
        paints.request(false);
        assert_eq!(paints.begin(), Some(u32::MAX));
        paints.request(true);
        assert_eq!(paints.finish(u32::MAX), (false, true));
        assert_eq!(paints.begin(), Some(0));
        assert_eq!(paints.finish(0), (true, false));
    }
}
