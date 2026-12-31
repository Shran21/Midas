//! Collecting data waits while a technician helps somebody at this device, so that picture and
//! input have the machine to themselves.

use std::{sync::Arc, time::Duration};

use tokio::sync::{Notify, watch};

/// A session left open must not hide the state of the device for longer than this.
const LONGEST: Duration = Duration::from_secs(3600);

#[derive(Clone)]
pub struct Quiet(Arc<watch::Sender<usize>>);

/// One support session; it is over when this goes away.
pub struct Busy(Quiet);

impl Default for Quiet {
    fn default() -> Self {
        Self(Arc::new(watch::Sender::new(0)))
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.0.send_modify(|sessions| *sessions -= 1);
    }
}

impl Quiet {
    pub fn begin(&self) -> Busy {
        self.0.send_modify(|sessions| *sessions += 1);
        Busy(self.clone())
    }

    /// Whether somebody is being helped now.
    pub fn busy(&self) -> bool {
        *self.0.borrow() > 0
    }

    async fn over(&self) {
        let mut sessions = self.0.subscribe();
        let _ = tokio::time::timeout(LONGEST, sessions.wait_for(|sessions| *sessions == 0)).await;
    }

    /// Waits until `after` has passed and nobody is being helped, or until somebody asks for the
    /// work now; `false` at the shutdown.
    pub async fn due(
        &self,
        after: Duration,
        asked: &Notify,
        shutdown: &mut watch::Receiver<bool>,
    ) -> bool {
        let scheduled = async {
            tokio::time::sleep(after).await;
            self.over().await;
        };
        tokio::select! {
            () = scheduled => true,
            () = asked.notified() => true,
            _ = shutdown.wait_for(|stop| *stop) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOON: Duration = Duration::from_millis(1);
    const A_WHILE: Duration = Duration::from_millis(100);

    #[tokio::test]
    async fn scheduled_work_waits_for_the_last_session_and_a_request_does_not() {
        let (quiet, asked) = (Quiet::default(), Notify::new());
        let (stop, mut shutdown) = watch::channel(false);
        assert!(quiet.due(SOON, &asked, &mut shutdown).await);

        let (first, second) = (quiet.begin(), quiet.begin());
        drop(first);
        let waiting = tokio::time::timeout(A_WHILE, quiet.due(SOON, &asked, &mut shutdown));
        assert!(waiting.await.is_err(), "one session is still open");
        asked.notify_one();
        assert!(quiet.due(SOON, &asked, &mut shutdown).await);
        let ends = async {
            tokio::time::sleep(A_WHILE).await;
            drop(second);
        };
        let (due, ()) = tokio::join!(quiet.due(SOON, &asked, &mut shutdown), ends);
        assert!(due);

        let _third = quiet.begin();
        stop.send_replace(true);
        assert!(!quiet.due(SOON, &asked, &mut shutdown).await);
    }
}
