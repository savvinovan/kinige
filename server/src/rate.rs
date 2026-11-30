//! Rate limits on login, recovery and the word checks (ADR-0001 §8.4): in memory, fixed windows, per normalized login and per
//! client address. Every attempt counts, whether or not the login exists, so a known and an unknown login are limited alike. The
//! numbers are the defaults of `Config`; real ones are slice 11's.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

/// Keys kept before expired windows are swept out.
const SWEEP_AT: usize = 10_000;
/// Hard ceiling on distinct keys tracked simultaneously so a flood cannot OOM the process.
const MAX_ENTRIES: usize = 50_000;
/// Minimum interval between full-map sweeps when the table stays above `SWEEP_AT`.
const SWEEP_COOLDOWN_MS: u64 = 1_000;

/// `limit` attempts in a window of `window_ms`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub limit: u32,
    pub window_ms: u64,
}

impl Rule {
    pub const fn new(limit: u32, window_ms: u64) -> Rule {
        Rule { limit, window_ms }
    }
}

/// What a refused attempt is told: how long until its window ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limited {
    pub retry_after_secs: u64,
}

#[derive(Debug, Default)]
pub struct Limiter {
    state: Mutex<LimiterState>,
}

#[derive(Debug, Default)]
struct LimiterState {
    windows: HashMap<String, Window>,
    last_sweep_ms: u64,
}

#[derive(Debug, Clone, Copy)]
struct Window {
    started_ms: u64,
    expires_ms: u64,
    count: u32,
}

impl Limiter {
    /// Counts one attempt under `key` and says whether it is allowed. The window starts at the first attempt and is not extended by
    /// refused ones.
    pub fn hit(&self, key: &str, rule: Rule, now_ms: u64) -> Result<(), Limited> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        maybe_sweep(&mut state, now_ms);
        hit_locked(&mut state.windows, key, rule, now_ms)
    }

    /// Checks `addr_key` first and only charges `login_key` when `addr_key` is within budget, so a rate-limited IP cannot burn
    /// per-login budgets to lock out other accounts.
    pub fn hit_addr_and_login(
        &self,
        addr_key: &str,
        addr_rule: Rule,
        login_key: &str,
        login_rule: Rule,
        now_ms: u64,
    ) -> Result<(), Limited> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        maybe_sweep(&mut state, now_ms);
        check_locked(&state.windows, addr_key, addr_rule, now_ms)?;
        let login_res = check_locked(&state.windows, login_key, login_rule, now_ms);
        // Always charge the IP budget for a non-IP-limited attempt.
        let _ = hit_locked(&mut state.windows, addr_key, addr_rule, now_ms);
        login_res?;
        hit_locked(&mut state.windows, login_key, login_rule, now_ms)
    }
}

fn maybe_sweep(state: &mut LimiterState, now_ms: u64) {
    if state.windows.len() >= SWEEP_AT
        && (now_ms.saturating_sub(state.last_sweep_ms) >= SWEEP_COOLDOWN_MS
            || state.last_sweep_ms == 0)
    {
        state.windows.retain(|_, w| now_ms < w.expires_ms);
        state.last_sweep_ms = now_ms;
    }
}

fn check_locked(
    windows: &HashMap<String, Window>,
    key: &str,
    rule: Rule,
    now_ms: u64,
) -> Result<(), Limited> {
    if let Some(window) = windows.get(key)
        && now_ms.saturating_sub(window.started_ms) < rule.window_ms
        && window.count >= rule.limit
    {
        let left_ms = rule
            .window_ms
            .saturating_sub(now_ms.saturating_sub(window.started_ms));
        return Err(Limited {
            retry_after_secs: left_ms.div_ceil(1000).max(1),
        });
    }
    Ok(())
}

fn hit_locked(
    windows: &mut HashMap<String, Window>,
    key: &str,
    rule: Rule,
    now_ms: u64,
) -> Result<(), Limited> {
    if !windows.contains_key(key) && windows.len() >= MAX_ENTRIES {
        windows.retain(|_, w| now_ms < w.expires_ms);
        if windows.len() >= MAX_ENTRIES {
            return Err(Limited {
                retry_after_secs: 1,
            });
        }
    }
    let window = windows.entry(key.to_string()).or_insert(Window {
        started_ms: now_ms,
        expires_ms: now_ms.saturating_add(rule.window_ms),
        count: 0,
    });
    if now_ms.saturating_sub(window.started_ms) >= rule.window_ms {
        *window = Window {
            started_ms: now_ms,
            expires_ms: now_ms.saturating_add(rule.window_ms),
            count: 0,
        };
    }
    if window.count >= rule.limit {
        let left_ms = rule
            .window_ms
            .saturating_sub(now_ms.saturating_sub(window.started_ms));
        return Err(Limited {
            retry_after_secs: left_ms.div_ceil(1000).max(1),
        });
    }
    window.count = window.count.saturating_add(1);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: Rule = Rule::new(3, 60_000);

    #[test]
    fn the_attempt_after_the_limit_is_refused_until_the_window_ends() {
        let limiter = Limiter::default();
        for _ in 0..3 {
            assert!(limiter.hit("a", RULE, 1_000).is_ok());
        }
        assert_eq!(
            limiter.hit("a", RULE, 10_000),
            Err(Limited {
                retry_after_secs: 51
            })
        );
        assert!(limiter.hit("a", RULE, 61_000).is_ok(), "a new window");
    }

    #[test]
    fn keys_are_independent_and_refused_attempts_do_not_extend_the_window() {
        let limiter = Limiter::default();
        for _ in 0..3 {
            assert!(limiter.hit("a", RULE, 0).is_ok());
        }
        assert!(limiter.hit("a", RULE, 59_999).is_err());
        assert!(limiter.hit("b", RULE, 59_999).is_ok());
        assert!(limiter.hit("a", RULE, 60_000).is_ok());
    }

    #[test]
    fn expired_windows_are_swept_when_the_map_is_large() {
        let limiter = Limiter::default();
        for n in 0..SWEEP_AT {
            let _ = limiter.hit(&format!("k{n}"), RULE, 0);
        }
        assert!(limiter.hit("late", RULE, 120_000).is_ok());
        let size = limiter
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .windows
            .len();
        assert_eq!(size, 1, "only the live window is left");
    }

    #[test]
    fn rate_limited_ip_does_not_burn_victim_login_budget() {
        let limiter = Limiter::default();
        let addr_rule = Rule::new(2, 60_000);
        let login_rule = Rule::new(2, 60_000);
        assert!(
            limiter
                .hit_addr_and_login("addr:evil", addr_rule, "login:a", login_rule, 1000)
                .is_ok()
        );
        assert!(
            limiter
                .hit_addr_and_login("addr:evil", addr_rule, "login:b", login_rule, 1000)
                .is_ok()
        );
        // Attacker IP is now limited: further attempts against victim must NOT burn victim's bucket.
        for _ in 0..5 {
            assert!(
                limiter
                    .hit_addr_and_login("addr:evil", addr_rule, "login:victim", login_rule, 1000)
                    .is_err()
            );
        }
        assert!(
            limiter
                .hit_addr_and_login("addr:good", addr_rule, "login:victim", login_rule, 1000)
                .is_ok()
        );
        assert!(
            limiter
                .hit_addr_and_login("addr:good", addr_rule, "login:victim", login_rule, 1000)
                .is_ok()
        );
    }

    #[test]
    fn short_window_sweep_preserves_active_long_window_entries() {
        let limiter = Limiter::default();
        let long_rule = Rule::new(1, 3_600_000);
        let short_rule = Rule::new(1, 60_000);
        assert!(limiter.hit("long:key", long_rule, 0).is_ok());
        for n in 0..SWEEP_AT {
            let _ = limiter.hit(&format!("s{n}"), short_rule, 0);
        }
        // Trigger sweep at 120s with short_rule: short entries expire, long_rule entry must stay active!
        assert!(limiter.hit("s_new", short_rule, 120_000).is_ok());
        assert!(limiter.hit("long:key", long_rule, 120_000).is_err());
    }
}
