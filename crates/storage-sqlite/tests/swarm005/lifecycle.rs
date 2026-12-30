pub use wealthfolio_storage_sqlite::candle_archive::recovery::lifecycle::*;

#[cfg(test)]
mod tests {
    use std::sync::{mpsc, Arc, Barrier};
    use std::thread;
    use wealthfolio_storage_sqlite::candle_archive::recovery::lifecycle::*;

    fn scope(symbol: &str) -> Scope {
        Scope {
            profile: "p".into(),
            db: "db".into(),
            connection: "c".into(),
            symbol: symbol.into(),
        }
    }

    fn ready(consent: bool) -> Lifecycle {
        let gate = Lifecycle::new();
        gate.select(scope("A"), consent);
        gate.set_foreground(true);
        gate.set_online(true);
        gate
    }

    fn started(gate: &Lifecycle, now: u64) -> RunTicket {
        match gate.start(Trigger::ColdStart, now) {
            Start::Started(run) => run,
            other => panic!("expected a run, got {other:?}"),
        }
    }

    #[test]
    fn consent_off_and_unavailable_conditions_issue_no_requests() {
        let gate = ready(false);
        assert_eq!(gate.start(Trigger::ColdStart, 0), Start::Blocked);
        let gate = ready(true);
        gate.set_online(false);
        assert_eq!(gate.start(Trigger::ColdStart, 0), Start::Blocked);
        gate.set_online(true);
        gate.set_foreground(false);
        assert_eq!(gate.start(Trigger::Resume, 0), Start::Blocked);
        gate.invalidate();
        gate.set_foreground(true);
        assert_eq!(gate.start(Trigger::Manual, 0), Start::Blocked);
    }

    #[test]
    fn simultaneous_starts_are_coalesced_and_only_one_attempt_is_in_flight() {
        let gate = ready(true);
        let barrier = Arc::new(Barrier::new(5));
        let handles: Vec<_> = [
            Trigger::ColdStart,
            Trigger::Resume,
            Trigger::Resume,
            Trigger::Manual,
        ]
        .into_iter()
        .map(|trigger| {
            let gate = gate.clone();
            let barrier = barrier.clone();
            thread::spawn(move || {
                barrier.wait();
                gate.start(trigger, 0)
            })
        })
        .collect();
        barrier.wait();
        let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert_eq!(
            results
                .iter()
                .filter(|x| matches!(x, Start::Started(_)))
                .count(),
            1
        );
        assert_eq!(
            results.iter().filter(|x| **x == Start::Coalesced).count(),
            3
        );
        let run = results
            .into_iter()
            .find_map(|x| {
                if let Start::Started(r) = x {
                    Some(r)
                } else {
                    None
                }
            })
            .unwrap();
        let first = gate.begin_request(&run, 1).unwrap();
        assert_eq!(gate.begin_request(&run, 2), None);
        assert!(gate.end_request(&first));
        let second = gate.begin_request(&run, 3).unwrap();
        assert!(!gate.is_valid(&first, 3));
        assert!(gate.is_valid(&second, 3));
    }

    #[test]
    fn transitions_invalidate_stale_responses_even_on_return_to_same_symbol() {
        let gate = ready(true);
        let run = started(&gate, 0);
        let old = gate.begin_request(&run, 1).unwrap();
        gate.select(scope("B"), true);
        gate.select(scope("A"), true);
        assert!(!gate.is_valid(&old, 2));
        assert_eq!(gate.with_valid(&old, 2, || 42), None);
        let run2 = started(&gate, 2);
        let current = gate.begin_request(&run2, 3).unwrap();
        assert!(gate.is_valid(&current, 3));
        for field in 0..3 {
            let mut other = scope("A");
            match field {
                0 => other.profile = "q".into(),
                1 => other.db = "db2".into(),
                _ => other.connection = "rotated".into(),
            }
            gate.select(other, true);
            assert!(!gate.is_valid(&current, 4));
        }
        gate.invalidate();
        assert!(!gate.is_valid(&current, 4));
    }

    #[test]
    fn background_and_network_loss_stop_new_pages_and_resume_unfinished_only() {
        let gate = ready(true);
        let run = started(&gate, 0);
        let req = gate.begin_request(&run, 1).unwrap();
        gate.set_foreground(false);
        assert!(!gate.may_request(&run, 2));
        assert!(gate.is_valid(&req, 2));
        assert!(gate.end_request(&req));
        assert!(gate.begin_request(&run, 2).is_none());
        gate.set_foreground(true);
        gate.set_online(false);
        assert!(gate.begin_request(&run, 3).is_none());
        assert!(gate.finish(&run, false));
        assert_eq!(gate.start(Trigger::NetworkRestored, 4), Start::Blocked);
        gate.set_online(true);
        let resumed = match gate.start(Trigger::NetworkRestored, 5) {
            Start::Started(r) => r,
            x => panic!("{x:?}"),
        };
        assert!(gate.finish(&resumed, true));
        assert_eq!(gate.start(Trigger::Resume, 6), Start::Blocked);
        assert_eq!(gate.start(Trigger::NetworkRestored, 6), Start::Blocked);
        gate.set_foreground(false);
        gate.set_foreground(true);
        let refreshed = match gate.start(Trigger::Resume, 7) {
            Start::Started(r) => r,
            x => panic!("{x:?}"),
        };
        assert!(gate.finish(&refreshed, true));
        assert_eq!(gate.start(Trigger::Resume, 8), Start::Blocked);
        assert!(matches!(gate.start(Trigger::Manual, 8), Start::Started(_)));
    }

    #[test]
    fn budget_expires_at_60_seconds_and_old_run_cannot_finish_new_run() {
        let gate = ready(true);
        let run = started(&gate, 100);
        let req = gate.begin_request(&run, 101).unwrap();
        assert!(gate.is_valid(&req, 60_099));
        assert!(!gate.is_valid(&req, 60_100));
        assert!(!gate.may_request(&run, 60_100));
        let next = match gate.start(Trigger::NetworkRestored, 60_100) {
            Start::Started(r) => r,
            x => panic!("{x:?}"),
        };
        assert!(!gate.finish(&run, true));
        assert!(gate.begin_request(&next, 60_101).is_some());
    }

    #[test]
    fn page_gets_one_shared_retry_including_reauthorization() {
        for first in [
            Failure::Unauthorized,
            Failure::Timeout,
            Failure::Unavailable503,
            Failure::GatewayTimeout504,
        ] {
            for second in [
                Failure::Unauthorized,
                Failure::Timeout,
                Failure::Unavailable503,
                Failure::GatewayTimeout504,
            ] {
                let gate = ready(true);
                let run = started(&gate, 0);
                let req = gate.begin_request(&run, 1).unwrap();
                let mut retries = PageRetry::new();
                assert_eq!(
                    retries.decide(&gate, &req, 2, first),
                    Decision::Retry {
                        reauthorize: first == Failure::Unauthorized
                    }
                );
                assert!(gate.end_request(&req));
                let req2 = gate.begin_request(&run, 3).unwrap();
                assert_eq!(retries.decide(&gate, &req2, 4, second), Decision::Stop);
            }
        }
    }

    #[test]
    fn permanent_failures_cooldowns_and_cancellation_stop_retry() {
        let gate = ready(true);
        let run = started(&gate, 0);
        let req = gate.begin_request(&run, 1).unwrap();
        for failure in [Failure::Forbidden, Failure::InvalidFormat, Failure::Other] {
            assert_eq!(
                PageRetry::new().decide(&gate, &req, 2, failure),
                Decision::Stop
            );
        }
        assert_eq!(
            PageRetry::new().decide(&gate, &req, 2, Failure::RateLimited { until_ms: 59_999 }),
            Decision::Cooldown {
                until_ms: 59_999,
                fits_budget: true
            }
        );
        assert_eq!(
            PageRetry::new().decide(&gate, &req, 2, Failure::RateLimited { until_ms: 60_000 }),
            Decision::Cooldown {
                until_ms: 60_000,
                fits_budget: false
            }
        );
        gate.set_foreground(false);
        assert_eq!(
            PageRetry::new().decide(&gate, &req, 3, Failure::Timeout),
            Decision::Stop
        );
        gate.invalidate();
        gate.set_foreground(true);
        assert_eq!(
            PageRetry::new().decide(&gate, &req, 3, Failure::Unauthorized),
            Decision::Stop
        );
    }

    #[test]
    fn tickets_cannot_cross_independent_lifecycle_instances() {
        let a = ready(true);
        let b = ready(true);
        let run_a = started(&a, 0);
        let run_b = started(&b, 0);
        let req_a = a.begin_request(&run_a, 1).unwrap();
        let req_b = b.begin_request(&run_b, 1).unwrap();
        assert!(!b.is_valid(&req_a, 1));
        assert!(!a.is_valid(&req_b, 1));
        assert_eq!(b.with_valid(&req_a, 1, || 1), None);
        assert!(!b.finish(&run_a, true));
        assert!(!b.end_request(&req_a));
    }

    #[test]
    fn invalidation_and_commit_are_serialized() {
        let gate = ready(true);
        let run = started(&gate, 0);
        let req = gate.begin_request(&run, 1).unwrap();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let writer_gate = gate.clone();
        let writer_req = req.clone();
        let writer = thread::spawn(move || {
            writer_gate.with_valid(&writer_req, 2, || {
                entered_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                7
            })
        });
        entered_rx.recv().unwrap();
        let revoke_gate = gate.clone();
        let revoke = thread::spawn(move || revoke_gate.invalidate());
        release_tx.send(()).unwrap();
        assert_eq!(writer.join().unwrap(), Some(7));
        revoke.join().unwrap();
        assert_eq!(gate.with_valid(&req, 3, || 8), None);
    }
}
