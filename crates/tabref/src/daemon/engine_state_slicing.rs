use std::time::Duration;

use tabref_core::{AppError, Deadline};

pub(super) const WAIT_SLICE: Duration = Duration::from_millis(100);
const WAIT_RELEASE: Duration = Duration::from_millis(1);

pub(super) fn sliced_wait<T>(
    deadline: Deadline,
    mut wait: impl FnMut(Deadline) -> Result<T, AppError>,
) -> Result<T, AppError> {
    let mut last_timeout = None;
    loop {
        if deadline.is_expired() {
            return Err(last_timeout
                .take()
                .unwrap_or_else(|| deadline.timeout_error()));
        }
        match wait(deadline) {
            Err(error) if tabref_cdp::is_timeout(&error) && !deadline.is_expired() => {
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
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;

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
}
