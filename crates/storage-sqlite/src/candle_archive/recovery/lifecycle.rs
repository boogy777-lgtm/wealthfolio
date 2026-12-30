//! Local, synchronous lifecycle model for the SWARM-005 simulator.
//! Times are monotonic milliseconds supplied by the simulator; no I/O occurs here.
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex,
};

static NEXT_OWNER_ID: AtomicU64 = AtomicU64::new(1);

pub const RUN_BUDGET_MS: u64 = 60_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub profile: String,
    pub db: String,
    pub connection: String,
    pub symbol: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    ColdStart,
    Resume,
    NetworkRestored,
    Manual,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunTicket {
    owner_id: u64,
    generation: u64,
    run_id: u64,
    deadline_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestTicket {
    run: RunTicket,
    request_id: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    Started(RunTicket),
    Coalesced,
    Blocked,
}

#[derive(Default)]
struct State {
    scope: Option<Scope>,
    owner_id: u64,
    resume_pending: bool,
    consent: bool,
    foreground: bool,
    online: bool,
    unfinished: bool,
    generation: u64,
    next_id: u64,
    active: Option<RunTicket>,
    current_request: Option<u64>,
}

/// Selection and commit checks share this lock. It is never held across simulated HTTP.
#[derive(Clone)]
pub struct Lifecycle(Arc<Mutex<State>>);

impl Default for Lifecycle {
    fn default() -> Self {
        let owner_id = NEXT_OWNER_ID
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .expect("lifecycle IDs exhausted");
        let state = State {
            owner_id,
            ..State::default()
        };
        Self(Arc::new(Mutex::new(state)))
    }
}

impl Lifecycle {
    pub fn is_running(&self) -> bool {
        self.0
            .lock()
            .expect("lifecycle mutex poisoned")
            .active
            .is_some()
    }

    pub fn is_admitted(&self) -> bool {
        let s = self.0.lock().expect("lifecycle mutex poisoned");
        s.scope.is_some() && s.consent && s.foreground && s.online
    }

    pub fn new() -> Self {
        Self::default()
    }

    /// Issue a new selection generation, including when returning from A to A via B.
    /// `consent` must already have been validated against this exact scope.
    pub fn select(&self, scope: Scope, consent: bool) {
        let mut s = self.0.lock().expect("lifecycle mutex poisoned");
        s.generation = s.generation.checked_add(1).expect("generation exhausted");
        s.scope = Some(scope);
        s.consent = consent;
        s.unfinished = true;
        s.active = None;
        s.current_request = None;
    }

    /// Lock, profile closure, key rotation, or revoke. A fresh selection is required.
    pub fn invalidate(&self) {
        let mut s = self.0.lock().expect("lifecycle mutex poisoned");
        s.generation = s.generation.checked_add(1).expect("generation exhausted");
        s.scope = None;
        s.consent = false;
        s.active = None;
        s.current_request = None;
    }

    pub fn set_foreground(&self, foreground: bool) {
        let mut s = self.0.lock().expect("lifecycle mutex poisoned");
        if foreground && !s.foreground {
            s.resume_pending = true;
        }
        s.foreground = foreground;
    }

    pub fn set_online(&self, online: bool) {
        self.0.lock().expect("lifecycle mutex poisoned").online = online;
    }

    pub fn start(&self, trigger: Trigger, now_ms: u64) -> Start {
        let mut s = self.0.lock().expect("lifecycle mutex poisoned");
        if s.scope.is_none() || !s.consent || !s.foreground || !s.online {
            return Start::Blocked;
        }
        if let Some(active) = &s.active {
            if now_ms < active.deadline_ms {
                s.resume_pending = false;
                return Start::Coalesced;
            }
            // An expired run can no longer issue requests or commit.
            s.active = None;
            s.current_request = None;
        }
        let eligible = match trigger {
            Trigger::Manual => true,
            Trigger::Resume => s.resume_pending,
            Trigger::ColdStart | Trigger::NetworkRestored => s.unfinished,
        };
        if !eligible {
            return Start::Blocked;
        }
        let Some(deadline_ms) = now_ms.checked_add(RUN_BUDGET_MS) else {
            return Start::Blocked;
        };
        s.next_id = s.next_id.checked_add(1).expect("ticket IDs exhausted");
        let run = RunTicket {
            owner_id: s.owner_id,
            generation: s.generation,
            run_id: s.next_id,
            deadline_ms,
        };
        s.resume_pending = false;
        s.active = Some(run.clone());
        s.current_request = None;
        s.unfinished = true;
        Start::Started(run)
    }

    fn valid_run(s: &State, run: &RunTicket, now_ms: u64) -> bool {
        s.scope.is_some()
            && s.consent
            && s.owner_id == run.owner_id
            && s.generation == run.generation
            && s.active.as_ref() == Some(run)
            && now_ms < run.deadline_ms
    }

    /// Used before scheduling a page or retry; going offline or background stops new work.
    pub fn may_request(&self, run: &RunTicket, now_ms: u64) -> bool {
        let s = self.0.lock().expect("lifecycle mutex poisoned");
        Self::valid_run(&s, run, now_ms) && s.foreground && s.online
    }

    /// Called once per HTTP attempt, immediately before dispatch.
    pub fn begin_request(&self, run: &RunTicket, now_ms: u64) -> Option<RequestTicket> {
        let mut s = self.0.lock().expect("lifecycle mutex poisoned");
        if !Self::valid_run(&s, run, now_ms)
            || !s.foreground
            || !s.online
            || s.current_request.is_some()
        {
            return None;
        }
        s.next_id = s.next_id.checked_add(1).expect("ticket IDs exhausted");
        let request_id = s.next_id;
        s.current_request = Some(request_id);
        Some(RequestTicket {
            run: run.clone(),
            request_id,
        })
    }

    /// Finish processing a response before dispatching the next page or retry.
    pub fn end_request(&self, ticket: &RequestTicket) -> bool {
        let mut s = self.0.lock().expect("lifecycle mutex poisoned");
        if s.active.as_ref() != Some(&ticket.run) || s.current_request != Some(ticket.request_id) {
            return false;
        }
        s.current_request = None;
        true
    }

    fn valid_request(s: &State, ticket: &RequestTicket, now_ms: u64) -> bool {
        Self::valid_run(s, &ticket.run, now_ms) && s.current_request == Some(ticket.request_id)
    }

    /// Check on response and again before publishing it to the active profile.
    pub fn is_valid(&self, ticket: &RequestTicket, now_ms: u64) -> bool {
        let s = self.0.lock().expect("lifecycle mutex poisoned");
        Self::valid_request(&s, ticket, now_ms)
    }

    /// Serialize the final write decision with selection/invalidation. The closure must
    /// be short and must not re-enter this lifecycle or perform network I/O.
    pub fn with_valid<T>(
        &self,
        ticket: &RequestTicket,
        now_ms: u64,
        commit: impl FnOnce() -> T,
    ) -> Option<T> {
        let s = self.0.lock().expect("lifecycle mutex poisoned");
        if Self::valid_request(&s, ticket, now_ms) {
            Some(commit())
        } else {
            None
        }
    }

    /// Complete a run; an interrupted or failed run remains eligible for a later event.
    pub fn finish(&self, run: &RunTicket, completed: bool) -> bool {
        let mut s = self.0.lock().expect("lifecycle mutex poisoned");
        if s.active.as_ref() != Some(run) {
            return false;
        }
        s.active = None;
        s.current_request = None;
        s.unfinished = !completed;
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Unauthorized,
    Timeout,
    Unavailable503,
    GatewayTimeout504,
    Forbidden,
    InvalidFormat,
    Other,
    RateLimited { until_ms: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Reauthorize once before the retry when true; the page has one shared retry.
    Retry {
        reauthorize: bool,
    },
    /// Caller persists the method cooldown. Waiting is permitted only if it fits.
    Cooldown {
        until_ms: u64,
        fits_budget: bool,
    },
    Stop,
}

/// Construct once per page, not once per HTTP attempt.
#[derive(Default)]
pub struct PageRetry {
    used: bool,
}

impl PageRetry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn decide(
        &mut self,
        gate: &Lifecycle,
        request: &RequestTicket,
        now_ms: u64,
        failure: Failure,
    ) -> Decision {
        if !gate.is_valid(request, now_ms) || !gate.may_request(&request.run, now_ms) {
            return Decision::Stop;
        }
        match failure {
            Failure::RateLimited { until_ms } => Decision::Cooldown {
                until_ms,
                fits_budget: until_ms < request.run.deadline_ms,
            },
            Failure::Unauthorized
            | Failure::Timeout
            | Failure::Unavailable503
            | Failure::GatewayTimeout504
                if !self.used =>
            {
                self.used = true;
                Decision::Retry {
                    reauthorize: failure == Failure::Unauthorized,
                }
            }
            _ => Decision::Stop,
        }
    }
}
