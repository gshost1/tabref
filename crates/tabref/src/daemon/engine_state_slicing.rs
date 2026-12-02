use std::{
    sync::{Mutex, MutexGuard, TryLockError},
    time::Duration,
};

use tabref_core::{AppError, Deadline};

pub(super) const WAIT_SLICE: Duration = Duration::from_millis(100);
const WAIT_RELEASE: Duration = Duration::from_millis(1);
const LOCK_RETRY: Duration = Duration::from_millis(1);

pub(super) fn lock_until<'a, T>(
    owner: &'a Mutex<T>,
    deadline: Deadline,
) -> Result<Option<MutexGuard<'a, T>>, AppError> {
    loop {
        match owner.try_lock() {
            Ok(guard) if !deadline.is_expired() => return Ok(Some(guard)),
            Ok(_) => return Ok(None),
            Err(TryLockError::WouldBlock) if !deadline.is_expired() => {
                std::thread::sleep(deadline.remaining().min(LOCK_RETRY));
            }
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Poisoned(_)) => {
                return Err(AppError::internal("Mirror browser owner is unusable"));
            }
        }
    }
}

fn retryable<T>(result: &Result<T, AppError>, deadline: Deadline) -> bool {
    result
        .as_ref()
        .is_err_and(|error| tabref_cdp::is_timeout(error) && !deadline.is_expired())
}

pub(super) struct WaitVerification<B> {
    before: Option<B>,
    captured: bool,
    finished: bool,
    error: Option<AppError>,
}

impl<B> WaitVerification<B> {
    pub(super) fn new() -> Self {
        Self {
            before: None,
            captured: false,
            finished: false,
            error: None,
        }
    }

    pub(super) fn capture(&mut self, before: impl FnOnce() -> Option<B>) {
        if !self.captured {
            self.before = before();
            self.captured = true;
        }
    }

    pub(super) fn finish<T>(
        &mut self,
        result: &Result<T, AppError>,
        deadline: Deadline,
        verify: impl FnOnce(Option<&B>) -> Result<(), AppError>,
    ) {
        if self.finished || retryable(result, deadline) {
            return;
        }
        self.finished = true;
        if let Err(error) = verify(self.before.as_ref()) {
            self.error = Some(error);
        }
    }

    pub(super) fn outcome<T>(self, result: Result<T, AppError>) -> Result<T, AppError> {
        match result {
            Ok(value) => self.error.map_or(Ok(value), Err),
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
pub(super) fn sliced_wait<T>(
    deadline: Deadline,
    wait: impl FnMut(Deadline) -> Result<T, AppError>,
) -> Result<T, AppError> {
    sliced_wait_with_timeout(deadline, wait, || deadline.timeout_error())
}

pub(super) fn sliced_wait_with_timeout<T>(
    deadline: Deadline,
    mut wait: impl FnMut(Deadline) -> Result<T, AppError>,
    mut expired: impl FnMut() -> AppError,
) -> Result<T, AppError> {
    let mut last_timeout = None;
    loop {
        if deadline.is_expired() {
            return Err(last_timeout.take().unwrap_or_else(&mut expired));
        }
        let result = wait(deadline);
        let retry = retryable(&result, deadline);
        match result {
            Err(error) if retry => {
                if error.kind() == Some("wait_timeout") {
                    last_timeout = Some(error);
                }
                std::thread::sleep(WAIT_RELEASE);
            }
            result => return result,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    use super::*;

    fn wait_timeout() -> AppError {
        AppError::timeout("not yet").with_details(serde_json::json!({"kind": "wait_timeout"}))
    }

    #[test]
    fn wait_slices_cap_each_engine_deadline() {
        let deadline = Deadline::after(180).expect("test deadline");
        let mut slices = Vec::new();
        let result: Result<(), AppError> = sliced_wait(deadline, |outer| {
            let slice = outer.capped(WAIT_SLICE);
            slices.push(slice.remaining());
            Err(wait_timeout())
        });
        assert_eq!(result.unwrap_err().kind(), Some("wait_timeout"));
        assert!(slices.len() >= 2, "{slices:?}");
        assert!(
            slices.iter().all(|remaining| *remaining <= WAIT_SLICE),
            "{slices:?}"
        );
        assert!(deadline.is_expired());
    }

    #[test]
    fn owner_lock_time_does_not_consume_a_slice() {
        let owner = Arc::new(Mutex::new(()));
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let release = {
            let owner = Arc::clone(&owner);
            thread::spawn(move || {
                let _guard = owner.lock().expect("test lock");
                held_tx.send(()).expect("held notice");
                thread::sleep(WAIT_SLICE + Duration::from_millis(50));
            })
        };
        held_rx.recv().expect("held notice");
        let deadline = Deadline::after(1_000).expect("test deadline");
        let mut starts = Vec::new();
        let mut calls = 0;
        let result: Result<(), AppError> = sliced_wait(deadline, |outer| {
            let _guard = owner.lock().expect("test lock");
            let slice = outer.capped(WAIT_SLICE);
            starts.push(slice.remaining());
            calls += 1;
            if slice.is_expired() {
                return Err(slice.timeout_error());
            }
            if calls == 1 {
                Err(wait_timeout())
            } else {
                Ok(())
            }
        });
        release.join().expect("release thread");
        assert!(result.is_ok());
        assert_eq!(calls, 2);
        assert!(
            starts.iter().all(|remaining| *remaining > WAIT_SLICE / 2),
            "{starts:?}"
        );
    }

    #[test]
    fn a_value_probe_slice_timeout_is_retried_without_masking_errors() {
        let deadline = Deadline::after(500).expect("test deadline");
        let mut calls = 0;
        let result: Result<(), AppError> = sliced_wait(deadline, |outer| {
            calls += 1;
            if calls != 1 {
                return Err(AppError::internal("probe broken"));
            }
            thread::sleep(outer.capped(WAIT_SLICE).remaining());
            Err(tabref_cdp::transport_timeout("Runtime.evaluate"))
        });
        assert_eq!(calls, 2);
        assert_eq!(result.unwrap_err().message, "probe broken");
    }

    #[test]
    fn timeouts_after_the_outer_deadline_are_not_retried() {
        let deadline = Deadline::after(30).expect("test deadline");
        let mut calls = 0;
        let result: Result<(), AppError> = sliced_wait(deadline, |outer| {
            calls += 1;
            thread::sleep(outer.remaining());
            Err(tabref_cdp::transport_timeout("Runtime.evaluate"))
        });
        assert_eq!(calls, 1);
        assert_eq!(result.unwrap_err().kind(), Some("cdp_timeout"));
    }

    #[test]
    fn wait_slices_release_their_exclusion_between_polls() {
        let owner = Arc::new(Mutex::new(()));
        let acquired = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let competitor = {
            let owner = Arc::clone(&owner);
            let acquired = Arc::clone(&acquired);
            let stop = Arc::clone(&stop);
            thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    if owner.try_lock().is_ok() {
                        acquired.store(true, Ordering::SeqCst);
                        break;
                    }
                    thread::yield_now();
                }
            })
        };
        let deadline = Deadline::after(60).expect("test deadline");
        let result: Result<(), AppError> = sliced_wait(deadline, |_| {
            let _guard = owner
                .lock()
                .map_err(|_| AppError::internal("poisoned test lock"))?;
            Err(wait_timeout())
        });
        stop.store(true, Ordering::SeqCst);
        competitor.join().expect("competitor thread");
        assert_eq!(result.unwrap_err().kind(), Some("wait_timeout"));
        assert!(acquired.load(Ordering::SeqCst));
    }

    #[test]
    fn owner_starvation_returns_the_active_wait_timeout_without_overshoot() {
        let owner = Arc::new(Mutex::new(()));
        let (first_tx, first_rx) = std::sync::mpsc::channel();
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let competitor = {
            let owner = Arc::clone(&owner);
            thread::spawn(move || {
                first_rx.recv().expect("first slice notice");
                let _guard = owner.lock().expect("competitor lock");
                held_tx.send(()).expect("held notice");
                thread::sleep(Duration::from_millis(180));
            })
        };
        let deadline = Deadline::after(120).expect("test deadline");
        let started = Instant::now();
        let condition = tabref_core::contract::WaitFor::Text("missing".into());
        let state = tabref_page::engine::MirrorEngine::wait_state();
        let mut calls = 0;
        let result: Result<(), AppError> = sliced_wait(deadline, |outer| {
            calls += 1;
            if calls == 2 {
                held_rx
                    .recv_timeout(Duration::from_millis(500))
                    .expect("competitor held notice");
            }
            let Some(_guard) = lock_until(&owner, outer)? else {
                return Err(tabref_page::engine::MirrorEngine::wait_timeout(
                    &condition,
                    state.as_ref(),
                    outer,
                ));
            };
            if calls == 1 {
                first_tx.send(()).expect("first slice notice");
            }
            Err(wait_timeout())
        });
        competitor.join().expect("competitor thread");
        let error = result.unwrap_err();
        assert_eq!(error.kind(), Some("wait_timeout"));
        assert_eq!(calls, 2);
        assert!(
            started.elapsed() < Duration::from_millis(195),
            "elapsed {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn a_multi_slice_wait_writes_exactly_one_verify_line() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("test clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "tabref-slicing-verify-{}-{unique}",
            std::process::id()
        ));
        let deadline = Deadline::after(230).expect("test deadline");
        let mut verification = WaitVerification::new();
        let mut calls = 0;
        let result: Result<(), AppError> = sliced_wait(deadline, |outer| {
            verification.capture(|| Some("before"));
            calls += 1;
            thread::sleep(outer.capped(WAIT_SLICE).remaining());
            let result: Result<(), AppError> = Err(wait_timeout());
            verification.finish(&result, outer, |before| {
                assert_eq!(before, Some(&"before"));
                let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
                writeln!(file, "{{}}")?;
                Ok(())
            });
            result
        });
        let result = verification.outcome(result);
        assert_eq!(result.unwrap_err().kind(), Some("wait_timeout"));
        assert!(calls >= 3, "{calls}");
        let lines = std::fs::read_to_string(&path).expect("verify lines");
        assert_eq!(lines.lines().count(), 1, "{lines}");
        std::fs::remove_file(path).expect("remove verify test file");
    }
}
