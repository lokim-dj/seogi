//! Restarting for a new version: the download runs whenever, but the app is
//! put in place and restarted only when nothing is being recorded or written
//! up, decided here where recordings start, so the shortcut, the banner and
//! the screens all keep to it.

use super::*;

/// Held from the moment a restart for a new version is agreed until the app
/// goes (or the install fails): no recording may start in between.
#[derive(Default)]
pub(super) struct RestartGate(AtomicBool);

impl RestartGate {
    /// Holds the gate if `free`; whether it is now held by this call.
    fn hold_if(&self, free: bool) -> bool {
        if free {
            self.0.store(true, std::sync::atomic::Ordering::Release);
        }
        free
    }

    /// Lets recordings start again.
    fn release(&self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
    }

    /// Whether a restart is under way.
    pub(super) fn held(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Acquire)
    }
}

/// Whether restarting now cuts nothing off: no recording, no meeting being
/// recorded or written up, and none the queue may take up this moment
/// (`due`: it marks a job Working only after taking it). One waiting for a
/// later try is picked up again after the restart.
fn free_to_restart(recording: bool, meetings: impl IntoIterator<Item = (Status, bool)>) -> bool {
    !recording
        && meetings
            .into_iter()
            .all(|(status, due)| !due && !matches!(status, Status::Recording | Status::Working))
}

impl Secretary {
    /// Agrees to restart for a new version if nothing would be cut off, and
    /// from then on refuses to start a recording. False while a recording
    /// or its minutes are under way: ask again when they end.
    pub fn begin_restart_for_update(&self) -> bool {
        // Under the recording's own lock, so none can start between the
        // look and the hold; and under the meetings' lock, which the queue
        // takes its next job under, so none is taken in between either.
        let recording = lock(&self.recording);
        let slots = lock(&self.slots);
        let now = now_ms();
        let meetings = slots
            .values()
            .map(|slot| (slot.summary.status, slot.due(now)));
        let held = self
            .restart_gate
            .hold_if(free_to_restart(recording.is_some(), meetings));
        drop(slots);
        if held {
            info!("Restarting for a new version; recordings wait");
        }
        held
    }

    /// The new version could not be put in place: recording works again.
    pub fn cancel_restart_for_update(&self) {
        self.restart_gate.release();
    }

    /// Refuses a recording while the app is restarting for a new version.
    /// Called with the recording's lock held.
    pub(super) fn refuse_while_restarting(&self) -> Result<()> {
        if self.restart_gate.held() {
            bail!(
                "{}",
                say(
                    &self.app,
                    "새 버전을 설치하고 다시 켜는 중이라 녹음을 시작할 수 없습니다",
                    "Seogi is restarting for a new version and cannot record yet",
                )
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restarts_only_when_nothing_would_be_cut_off() {
        assert!(free_to_restart(false, []));
        // Waiting, but not due yet (a retry later, a model still coming):
        // picked up again after the restart.
        assert!(free_to_restart(
            false,
            [
                (Status::Done, false),
                (Status::Queued, false),
                (Status::Transcribed, false),
                (Status::Failed, false),
            ]
        ));
        assert!(!free_to_restart(true, []));
        assert!(!free_to_restart(
            false,
            [(Status::Done, false), (Status::Recording, false)]
        ));
        assert!(!free_to_restart(false, [(Status::Working, false)]));
    }

    #[test]
    fn a_job_the_queue_may_take_now_holds_the_restart_back() {
        // The queue takes a due job and marks it Working only afterwards:
        // agreeing in between would cut that work off.
        assert!(!free_to_restart(false, [(Status::Queued, true)]));
        assert!(!free_to_restart(false, [(Status::Transcribed, true)]));
    }

    #[test]
    fn the_gate_holds_only_when_free_and_until_released() {
        let gate = RestartGate::default();
        assert!(!gate.hold_if(false));
        assert!(!gate.held());
        assert!(gate.hold_if(true));
        assert!(gate.held());
        gate.release();
        assert!(!gate.held());
    }
}
