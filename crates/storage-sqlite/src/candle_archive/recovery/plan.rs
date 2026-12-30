//! Pure M5 recovery planning for the local simulator.
//!
//! Windows are half-open UTC epoch seconds. `unavailable` is the part of the
//! requested horizon outside provider depth; it does not assert that locally
//! stored observations in that interval are missing. `unavailable_missing`
//! identifies absent confirmed trading slots within that prefix. `unknown` marks calendar
//! uncertainty even where an observation exists. A page may span an already
//! stored slot or a break when multiple needed ranges share a UTC date.

const M5: i64 = 300;
const DAY: i64 = 86_400;
const DEPTH: i64 = 30 * DAY;
const MAX_ACTUAL: usize = 1_000_000;
const MAX_SLOTS: i128 = 1_000_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Window {
    pub start: i64,
    pub end: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Slot {
    Trading,
    Break,
    Unknown,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Plan {
    pub pages: Vec<Window>,
    pub missing: Vec<Window>,
    pub unknown: Vec<Window>,
    pub unavailable: Vec<Window>,
    pub unavailable_missing: Vec<Window>,
    pub end: i64,
}

fn floor_grid(t: i128) -> i128 {
    t.div_euclid(i128::from(M5)) * i128::from(M5)
}

fn ceil_grid(t: i128) -> i128 {
    -floor_grid(-t)
}

fn seconds(t: i128) -> Result<i64, &'static str> {
    i64::try_from(t).map_err(|_| "time out of range")
}

fn add_interval(windows: &mut Vec<Window>, window: Window) {
    if let Some(last) = windows.last_mut() {
        if last.end == window.start {
            last.end = window.end;
            return;
        }
    }
    windows.push(window);
}

/// Test a returned candle start independently of the provider's end semantics.
pub fn page_contains(page: Window, candle_start: i64) -> bool {
    candle_start.rem_euclid(M5) == 0 && page.start <= candle_start && candle_start < page.end
}

/// Plan missing bars, two recent accessible observations, and an optional recheck.
///
/// `actual` must contain strictly increasing, grid-aligned candle starts. The
/// recheck includes only whole M5 intervals contained by its half-open window.
/// The result has at most 31 pages, one per affected UTC date.
pub fn plan(
    now: i64,
    delay: i64,
    start: i64,
    actual: &[i64],
    slot: impl Fn(i64) -> Slot,
    recheck: Option<Window>,
) -> Result<Plan, &'static str> {
    if delay < 0 {
        return Err("negative delay");
    }
    if actual.len() > MAX_ACTUAL {
        return Err("too many observations");
    }
    if actual.iter().any(|t| t.rem_euclid(M5) != 0) || actual.windows(2).any(|w| w[0] >= w[1]) {
        return Err("observations must be sorted, unique and on the M5 grid");
    }
    if recheck.is_some_and(|w| w.start >= w.end) {
        return Err("invalid recheck");
    }
    let end = seconds(floor_grid(i128::from(now) - i128::from(delay)))?;
    let first = seconds(ceil_grid(i128::from(start)))?;
    let depth = seconds(ceil_grid(i128::from(now) - i128::from(DEPTH)))?;
    if first > end {
        return Err("start after end");
    }

    if (i128::from(end) - i128::from(first)) / i128::from(M5) > MAX_SLOTS {
        return Err("requested horizon too large");
    }

    let mut result = Plan {
        pages: Vec::new(),
        missing: Vec::new(),
        unknown: Vec::new(),
        unavailable: Vec::new(),
        unavailable_missing: Vec::new(),
        end,
    };
    if first < depth.min(end) {
        result.unavailable.push(Window {
            start: first,
            end: depth.min(end),
        });
    }
    let mut candidates = Vec::new();
    let mut t = first;
    while t < end {
        let next = t + M5; // end and t are aligned, and next <= end.
        let present = actual.binary_search(&t).is_ok();
        let state = slot(t);
        let w = Window {
            start: t,
            end: next,
        };
        if state == Slot::Unknown {
            add_interval(&mut result.unknown, w);
        }
        if !present && state == Slot::Trading {
            if t < depth {
                add_interval(&mut result.unavailable_missing, w);
            } else {
                add_interval(&mut result.missing, w);
            }
        }
        if t >= depth && !present && state != Slot::Break {
            candidates.push(w);
        }
        t = next;
    }

    // Recheck the latest stored observations, including those just before start.
    for &t in actual
        .iter()
        .rev()
        .filter(|&&t| t >= depth && t < end)
        .filter(|&&t| slot(t) != Slot::Break)
        .take(2)
    {
        candidates.push(Window {
            start: t,
            end: t + M5,
        });
    }
    if let Some(w) = recheck {
        let left = ceil_grid(i128::from(w.start)).max(i128::from(depth));
        let right = floor_grid(i128::from(w.end)).min(i128::from(end));
        if left < right {
            let mut t = seconds(left)?;
            let right = seconds(right)?;
            while t < right {
                if slot(t) != Slot::Break {
                    candidates.push(Window {
                        start: t,
                        end: t + M5,
                    });
                }
                t += M5;
            }
        }
    }

    candidates.sort_unstable_by_key(|w| w.start);
    for w in candidates {
        if let Some(last) = result.pages.last_mut() {
            if last.start.div_euclid(DAY) == w.start.div_euclid(DAY) {
                last.end = last.end.max(w.end);
                continue;
            }
        }
        result.pages.push(w);
    }
    Ok(result)
}
