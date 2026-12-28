//! Politeness for lichess.org: at most one cloud-eval request at a time, spaced out, and a pause of
//! at least a minute after a 429.
//!
//! The Lichess API intro asks every client to send an identifying `User-Agent`, to "only make one
//! request at a time", and — on a 429 — to wait at least a minute and then slow down. This module
//! is the arithmetic half of that rule only: it answers "how long until the next request may
//! start", and the caller does the sleeping. That keeps the policy testable with a fake clock and
//! keeps local analysis unaffected — a paused lookup never blocks anything except the next lookup.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Minimum spacing between two requests by default: one per second, the figure measured as
/// comfortable for `/api/cloud-eval` (Cloudflare serves repeats from its edge cache).
pub const DEFAULT_MIN_INTERVAL_MS: i64 = 1_000;

/// Pause after a 429. Lichess asks for at least a minute; the API does not promise a shorter one,
/// and a retry that is too early makes the block longer.
pub const DEFAULT_BACKOFF_MS: i64 = 60_000;

/// Short pause after a transient failure (network error, timeout, or 5xx) so queued games skip an
/// offline or failing provider instead of each waiting for a full request timeout, while letting
/// the provider recover quickly once connectivity returns.
pub const DEFAULT_FAILURE_BACKOFF_MS: i64 = 15_000;

/// Upper bound on a server-supplied `Retry-After` pause (15 minutes) so a huge or broken header
/// cannot disable cloud lookups indefinitely.
pub const MAX_RETRY_AFTER_MS: i64 = 15 * 60 * 1_000;

/// Where the limiter reads "now" from.
pub trait Clock: Send + Sync {
    /// Unix milliseconds.
    fn now_ms(&self) -> i64;
}

/// The process's clock: Unix milliseconds at the first reading, then advanced by a monotonic
/// clock. Spacing and pauses only compare readings, so a wall-clock correction (NTP, a user
/// setting the date back) can neither stall lookups for the size of the jump nor cut a 429 pause
/// short.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        static ORIGIN: OnceLock<(Instant, i64)> = OnceLock::new();
        let (start, unix_ms) = *ORIGIN.get_or_init(|| {
            let unix_ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
                .unwrap_or(0);
            (Instant::now(), unix_ms)
        });
        let elapsed = i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX);
        unix_ms.saturating_add(elapsed)
    }
}

/// A clock the tests move by hand.
#[derive(Debug, Default)]
pub struct ManualClock {
    ms: AtomicI64,
}

impl ManualClock {
    pub fn new(start_ms: i64) -> ManualClock {
        ManualClock {
            ms: AtomicI64::new(start_ms),
        }
    }

    /// Move the clock forward.
    pub fn advance(&self, ms: i64) {
        self.ms.fetch_add(ms, Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn now_ms(&self) -> i64 {
        self.ms.load(Ordering::SeqCst)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RatePolicy {
    /// Smallest gap between two request starts.
    pub min_interval_ms: i64,
    /// Pause after a 429; never shorter than a minute.
    pub backoff_ms: i64,
}

impl Default for RatePolicy {
    fn default() -> RatePolicy {
        RatePolicy {
            min_interval_ms: DEFAULT_MIN_INTERVAL_MS,
            backoff_ms: DEFAULT_BACKOFF_MS,
        }
    }
}

impl RatePolicy {
    /// A policy that never waits: for fixture tests and for a caller that has its own pacing.
    pub fn immediate() -> RatePolicy {
        RatePolicy {
            min_interval_ms: 0,
            backoff_ms: 0,
        }
    }

    fn is_immediate(&self) -> bool {
        self.min_interval_ms == 0 && self.backoff_ms == 0
    }

    /// The backoff actually used: a minute at least, whatever the caller asked for. The one
    /// exception is [`RatePolicy::immediate`] (no spacing *and* no pause at all), which exists for
    /// fixture tests where waiting a minute would be absurd and is never used against lichess.org.
    fn effective_backoff_ms(&self) -> i64 {
        if self.is_immediate() {
            return 0;
        }
        self.backoff_ms.max(DEFAULT_BACKOFF_MS)
    }

    /// Short pause after a transient network error, timeout, or 5xx response.
    fn effective_failure_backoff_ms(&self) -> i64 {
        if self.is_immediate() {
            return 0;
        }
        DEFAULT_FAILURE_BACKOFF_MS
    }
}

#[derive(Debug, Default)]
struct State {
    /// Earliest start allowed by the spacing rule.
    earliest_next_ms: i64,
    /// Earliest start allowed after a 429.
    paused_until_ms: i64,
    requests: u64,
    rate_limited: u64,
}

/// Spacing plus 429 pause. Every method is cheap and never holds the lock across an await.
#[derive(Debug)]
pub struct RateLimiter {
    policy: RatePolicy,
    state: Mutex<State>,
}

impl RateLimiter {
    pub fn new(policy: RatePolicy) -> RateLimiter {
        RateLimiter {
            policy,
            state: Mutex::new(State::default()),
        }
    }

    pub fn policy(&self) -> RatePolicy {
        self.policy
    }

    /// How long a request issued at `now_ms` still has to wait, in milliseconds (0 = go).
    pub fn wait_for(&self, now_ms: i64) -> i64 {
        let state = self.state.lock().expect("rate limiter");
        let earliest = state.earliest_next_ms.max(state.paused_until_ms);
        (earliest - now_ms).max(0)
    }

    /// Reserve the slot that starts at `now_ms`: afterwards nothing may start before
    /// `now + min_interval`.
    pub fn record_request(&self, now_ms: i64) {
        let mut state = self.state.lock().expect("rate limiter");
        state.requests += 1;
        state.earliest_next_ms = now_ms.saturating_add(self.policy.min_interval_ms);
    }

    /// Account for a response: a 429 pauses every further request for at least the backoff, a 5xx
    /// sets a short failure pause, and a 2xx or 404 clears an older pause.
    pub fn record_response(&self, now_ms: i64, status: u16) {
        self.record_response_with_retry_after(now_ms, status, None);
    }

    /// Like [`RateLimiter::record_response`], honouring a parsed `Retry-After` duration when it is
    /// longer than the default pause (capped at [`MAX_RETRY_AFTER_MS`]).
    pub fn record_response_with_retry_after(
        &self,
        now_ms: i64,
        status: u16,
        retry_after_ms: Option<i64>,
    ) {
        let mut state = self.state.lock().expect("rate limiter");
        if status == 429 {
            state.rate_limited += 1;
            if !self.policy.is_immediate() {
                let base = self.policy.effective_backoff_ms();
                let pause = retry_after_ms
                    .map(|ms| ms.clamp(0, MAX_RETRY_AFTER_MS))
                    .map_or(base, |ms| ms.max(base));
                state.paused_until_ms = state.paused_until_ms.max(now_ms.saturating_add(pause));
            }
        } else if (500..600).contains(&status) {
            if !self.policy.is_immediate() {
                let base = self.policy.effective_failure_backoff_ms();
                let pause = retry_after_ms
                    .map(|ms| ms.clamp(0, MAX_RETRY_AFTER_MS))
                    .map_or(base, |ms| ms.max(base));
                state.paused_until_ms = state.paused_until_ms.max(now_ms.saturating_add(pause));
            }
        } else if (200..300).contains(&status) || status == 404 {
            state.paused_until_ms = 0;
        }
    }

    /// Account for a transport failure (offline, DNS failure, timeout) so subsequent games skip
    /// this provider briefly instead of each waiting for a full request timeout.
    pub fn record_failure(&self, now_ms: i64) {
        let pause = self.policy.effective_failure_backoff_ms();
        if pause == 0 {
            return;
        }
        let mut state = self.state.lock().expect("rate limiter");
        state.paused_until_ms = state.paused_until_ms.max(now_ms.saturating_add(pause));
    }

    /// Requests started through this limiter, and how many of the responses were 429.
    pub fn counts(&self) -> (u64, u64) {
        let state = self.state.lock().expect("rate limiter");
        (state.requests, state.rate_limited)
    }
}

impl Default for RateLimiter {
    fn default() -> RateLimiter {
        RateLimiter::new(RatePolicy::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_one_per_second_and_a_minute_of_backoff() {
        let policy = RatePolicy::default();
        assert_eq!(policy.min_interval_ms, 1_000);
        assert_eq!(policy.backoff_ms, 60_000);
    }

    #[test]
    fn the_first_request_goes_at_once_and_the_next_one_waits() {
        let clock = ManualClock::new(10_000);
        let limiter = RateLimiter::default();
        assert_eq!(limiter.wait_for(clock.now_ms()), 0);

        limiter.record_request(clock.now_ms());
        // wait_for is pure: the same instant still reports the full gap.
        assert_eq!(
            limiter.wait_for(clock.now_ms()),
            1_000,
            "the gap starts now"
        );

        // The gap only clears once the clock moves past it.
        clock.advance(400);
        assert_eq!(limiter.wait_for(clock.now_ms()), 600);
        clock.advance(600);
        assert_eq!(limiter.wait_for(clock.now_ms()), 0);
    }

    #[test]
    fn requests_are_spaced_by_the_interval() {
        let clock = ManualClock::new(0);
        let limiter = RateLimiter::new(RatePolicy {
            min_interval_ms: 250,
            backoff_ms: 60_000,
        });
        for step in 0..5 {
            assert_eq!(limiter.wait_for(clock.now_ms()), 0, "step {step}");
            limiter.record_request(clock.now_ms());
            clock.advance(250);
        }
        assert_eq!(limiter.counts().0, 5);
    }

    #[test]
    fn a_429_pauses_for_at_least_a_minute() {
        let clock = ManualClock::new(5_000);
        let limiter = RateLimiter::default();
        limiter.record_request(clock.now_ms());
        limiter.record_response(clock.now_ms(), 429);

        assert_eq!(limiter.wait_for(clock.now_ms()), 60_000);
        clock.advance(59_999);
        assert_eq!(limiter.wait_for(clock.now_ms()), 1, "a minute is a minute");
        clock.advance(1);
        assert_eq!(limiter.wait_for(clock.now_ms()), 0);
        assert_eq!(limiter.counts().1, 1);
    }

    #[test]
    fn a_short_backoff_is_raised_to_a_minute() {
        let clock = ManualClock::new(0);
        let limiter = RateLimiter::new(RatePolicy {
            min_interval_ms: 10,
            backoff_ms: 500,
        });
        limiter.record_response(clock.now_ms(), 429);
        assert_eq!(
            limiter.wait_for(clock.now_ms()),
            60_000,
            "Lichess asks for a full minute"
        );
    }

    #[test]
    fn a_pause_wins_over_the_spacing_rule() {
        let clock = ManualClock::new(0);
        let limiter = RateLimiter::new(RatePolicy {
            min_interval_ms: 90_000,
            backoff_ms: 60_000,
        });
        limiter.record_response(clock.now_ms(), 429);
        limiter.record_request(clock.now_ms());
        assert_eq!(limiter.wait_for(clock.now_ms()), 90_000);
    }

    #[test]
    fn a_successful_response_clears_an_older_pause() {
        let clock = ManualClock::new(0);
        let limiter = RateLimiter::default();
        limiter.record_response(clock.now_ms(), 429);
        assert_eq!(limiter.wait_for(clock.now_ms()), 60_000);
        clock.advance(60_000);
        limiter.record_response(clock.now_ms(), 200);
        assert_eq!(limiter.wait_for(clock.now_ms()), 0);
        assert_eq!(limiter.counts().1, 1, "the 429 is still counted");
    }

    #[test]
    fn an_immediate_policy_never_waits() {
        let clock = ManualClock::new(0);
        let limiter = RateLimiter::new(RatePolicy::immediate());
        for _ in 0..3 {
            assert_eq!(limiter.wait_for(clock.now_ms()), 0);
            limiter.record_request(clock.now_ms());
        }
        limiter.record_response(clock.now_ms(), 429);
        assert_eq!(limiter.wait_for(clock.now_ms()), 0);
    }

    #[test]
    fn the_system_clock_reads_a_plausible_now() {
        let now = SystemClock.now_ms();
        assert!(now > 1_704_067_200_000, "{now}");
    }

    #[test]
    fn retry_after_extends_a_429_pause_and_is_capped() {
        let clock = ManualClock::new(10_000);
        let limiter = RateLimiter::default();

        // Shorter than the 60s default -> keeps the 60s default.
        limiter.record_response_with_retry_after(clock.now_ms(), 429, Some(15_000));
        assert_eq!(limiter.wait_for(clock.now_ms()), DEFAULT_BACKOFF_MS);

        // Longer than the 60s default -> honours Retry-After.
        limiter.record_response_with_retry_after(clock.now_ms(), 429, Some(120_000));
        assert_eq!(limiter.wait_for(clock.now_ms()), 120_000);

        // Enormous header -> capped at MAX_RETRY_AFTER_MS.
        limiter.record_response_with_retry_after(clock.now_ms(), 429, Some(i64::MAX));
        assert_eq!(limiter.wait_for(clock.now_ms()), MAX_RETRY_AFTER_MS);
    }

    #[test]
    fn transient_failures_and_5xx_pause_briefly_and_recover_quickly() {
        let clock = ManualClock::new(1_000);
        let limiter = RateLimiter::default();

        limiter.record_failure(clock.now_ms());
        assert_eq!(limiter.wait_for(clock.now_ms()), DEFAULT_FAILURE_BACKOFF_MS);
        clock.advance(DEFAULT_FAILURE_BACKOFF_MS);
        assert_eq!(limiter.wait_for(clock.now_ms()), 0);

        limiter.record_response(clock.now_ms(), 503);
        assert_eq!(limiter.wait_for(clock.now_ms()), DEFAULT_FAILURE_BACKOFF_MS);
        // A 404 or 200 clears the pause on recovery.
        limiter.record_response(clock.now_ms(), 404);
        assert_eq!(limiter.wait_for(clock.now_ms()), 0);
    }
}
