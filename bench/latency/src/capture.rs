//! Frame evidence for the Windows capture benchmark. Times are monotonic milliseconds.

pub const WINDOW_MS: f64 = 2500.0;
pub const LIVE_MS: f64 = 150.0;
const HOLD_MS: f64 = 300.0;
const MAX_GAP_MS: f64 = 100.0;

// Two reference levels let the same decoder read both dimmed and untinted screenshots.
// Complementary cells reject flat covers, partially painted markers and damaged bits.
pub const CELLS: usize = 2 + 32 * 2;

pub fn encode(frame: u32) -> [u32; CELLS] {
    let mut cells = [0x202020; CELLS];
    cells[1] = 0xf0f0f0;
    for bit in 0..32 {
        cells[2 + 2 * bit + ((frame >> bit) & 1) as usize] = 0xf0f0f0;
    }
    cells
}

pub fn decode(cells: [u8; CELLS]) -> Option<u32> {
    let [low, high, ..] = cells;
    if high.saturating_sub(low) < 12 {
        return None;
    }
    let mut frame = 0;
    for (bit, &[left, right]) in cells[2..].as_chunks::<2>().0.iter().enumerate() {
        if left.abs_diff(low) <= 2 && right.abs_diff(high) <= 2 {
            frame |= 1 << bit;
        } else if left.abs_diff(high) > 2 || right.abs_diff(low) > 2 {
            return None;
        }
    }
    Some(frame)
}

#[derive(Clone, Copy, Debug)]
pub struct Probe {
    pub started: f64,
    pub read: f64,
    pub drawn: u32,
    pub seen: Option<u32>,
    // Zero when the two points disagree or the covering window changed during readback.
    pub owner: isize,
}

#[derive(Debug, PartialEq)]
pub struct Capture {
    pub frozen: f64,
    pub first_read: f64,
    pub source: f64,
    pub confirmed: f64,
    pub samples: usize,
    pub max_gap: f64,
}

pub fn live_marker(probes: &[Probe], fixture: isize, now: f64) -> Option<u32> {
    let recent = probes.iter().rev().take_while(|p| now - p.read <= LIVE_MS);
    let mut previous = None;
    let mut changes = 0;
    for p in recent {
        if p.owner != fixture || p.seen.is_none() {
            break;
        }
        if previous.is_some() && previous != p.seen {
            changes += 1;
            if changes == 2 {
                return probes.last()?.seen;
            }
        }
        previous = p.seen;
    }
    None
}

pub fn judge(probes: &[Probe], press: f64, fixture: isize, cover: isize) -> Option<Capture> {
    if cover == 0 || cover == fixture {
        return None;
    }
    // A read straddling key-down belongs to neither side.
    let before = probes.partition_point(|p| p.read <= press);
    live_marker(&probes[..before], fixture, press)?;
    let end = press + WINDOW_MS;
    let watched = &probes[..probes.partition_point(|p| p.read <= end)];
    let last = watched.last()?;
    let marker = last.seen?;
    let count = watched
        .iter()
        .rev()
        .take_while(|p| p.started > press && p.owner == cover && p.seen == Some(marker))
        .count();
    let stable = &watched[watched.len() - count..];
    let first = stable.first()?;
    let repeat = stable.get(1)?;
    // The marker must be one this fixture actually issued during this trial.
    let source = watched
        .iter()
        .rev()
        .take_while(|p| p.started >= press - LIVE_MS)
        .find(|p| p.drawn == marker)?;
    // Missing the onset would charge the observer's stall to the tool.
    // Liveness above guarantees at least one completed read before the press.
    let max_gap = watched[before - 1..]
        .windows(2)
        .map(|p| p[1].read - p[0].read)
        .fold(end - last.read, f64::max);
    if source.started > first.started
        || first.drawn == repeat.drawn
        || last.read - repeat.read < HOLD_MS
        || max_gap > MAX_GAP_MS
    {
        return None;
    }
    Some(Capture {
        frozen: repeat.read - press,
        first_read: first.read - press,
        source: source.started - press,
        confirmed: last.read - press,
        samples: count,
        max_gap,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: isize = 1;
    const TOOL: isize = 2;
    const PRESS: f64 = 1000.0;

    // An untinted overlay appears at 60 ms with a copy of the preceding live frame.
    fn trial() -> Vec<Probe> {
        (0..=260)
            .map(|i| {
                let time = PRESS - 100.0 + f64::from(i) * 10.0;
                Probe {
                    started: time - 2.0,
                    read: time,
                    drawn: i,
                    seen: Some(i.min(15)),
                    owner: if i < 16 { FIXTURE } else { TOOL },
                }
            })
            .collect()
    }

    #[test]
    fn marker_survives_dimming_but_not_solid_or_corrupt_pixels() {
        for frame in [0, 1, 0xabcdef98, u32::MAX] {
            let mut cells = encode(frame).map(|c| (c as u8) / 3);
            assert_eq!(decode(cells), Some(frame));
            cells[2] = cells[3];
            assert_eq!(decode(cells), None);
        }
        assert_eq!(decode([0; CELLS]), None);
    }

    #[test]
    fn timing_requires_an_observed_repeat_under_the_tool() {
        let capture = judge(&trial(), PRESS, FIXTURE, TOOL).unwrap();
        assert_eq!(capture.source, 48.0);
        assert_eq!(capture.first_read, 60.0);
        assert_eq!(capture.frozen, 70.0);
        assert_eq!(capture.confirmed, 2500.0);
        assert_eq!(capture.samples, 245);
        assert_eq!(capture.max_gap, 10.0);
    }

    #[test]
    fn snipaste_matching_pre_key_pixels_do_not_prove_a_1_2_ms_capture() {
        // Blacksmith run 48088521959 recorded brightness, not frame IDs or ownership.
        // Use the observed levels as IDs and let the simulated fixture keep moving.
        let mut frames: Vec<_> = include_str!("snipaste-trial-8.txt")
            .lines()
            .enumerate()
            .map(|(i, line)| {
                let columns: Vec<_> = line.split_whitespace().collect();
                let t: f64 = columns[2].parse().unwrap();
                let level = columns[7].parse::<f64>().unwrap() as u32;
                Probe {
                    started: t - 0.1,
                    read: t,
                    drawn: if t < 0.0 { level } else { 256 + i as u32 },
                    seen: Some(level),
                    owner: if t < 0.0 { FIXTURE } else { 0 },
                }
            })
            .collect();
        assert_eq!(frames[3].read, 1.2);
        assert_eq!(frames[3].seen, frames[2].seen);
        assert_eq!(judge(&frames, 0.0, FIXTURE, TOOL), None);
        // With hypothetical coverage beginning at 54.6 ms, only the next
        // read can count. The old trace itself cannot be rescored.
        for p in &mut frames[4..] {
            p.owner = TOOL;
        }
        assert_eq!(judge(&frames, 0.0, FIXTURE, TOOL).unwrap().frozen, 69.3);
    }

    #[test]
    fn a_read_started_before_key_down_does_not_confirm_a_capture() {
        let mut frames = trial();
        for p in &mut frames[11..] {
            p.seen = Some(10);
            p.owner = TOOL;
        }
        frames[11].started = PRESS - 1.0;
        assert_eq!(judge(&frames, PRESS, FIXTURE, TOOL).unwrap().frozen, 30.0);
        frames[13].drawn = frames[12].drawn;
        assert_eq!(judge(&frames, PRESS, FIXTURE, TOOL), None);
    }

    #[test]
    fn silence_stale_content_motion_and_wrong_owner_never_score() {
        let check = |frames: &[Probe]| assert_eq!(judge(frames, PRESS, FIXTURE, TOOL), None);
        check(&trial()[..17]);
        check(&trial()[10..]);
        check(&trial()[..245]);
        for invalid in [None, Some(9999), Some(200)] {
            let mut frames = trial();
            for p in &mut frames[16..] {
                p.seen = invalid;
            }
            check(&frames);
        }
        let mut frames = trial();
        frames.drain(11..22);
        check(&frames);
        let mut frames = trial();
        frames.drain(80..100);
        check(&frames);
        let mut frames = trial();
        frames.last_mut().unwrap().owner = 3;
        check(&frames);
        for p in &mut frames {
            p.owner = FIXTURE;
        }
        check(&frames);
        for p in &mut frames[16..] {
            p.owner = TOOL;
            p.seen = Some(p.drawn);
        }
        check(&frames);
    }

    #[test]
    fn a_gap_during_startup_invalidates_an_otherwise_stable_capture() {
        let mut frames = trial();
        // The last pre-key marker is still a valid source even if the
        // observer misses the start of the overlay.
        for p in &mut frames[16..] {
            p.seen = Some(10);
        }
        frames.drain(11..20);
        assert_eq!(judge(&frames, PRESS, FIXTURE, TOOL).unwrap().max_gap, 100.0);
        frames.remove(11);
        assert_eq!(judge(&frames, PRESS, FIXTURE, TOOL), None);
    }

    #[test]
    fn resumed_motion_resets_confirmation_and_late_freezes_fail() {
        let mut frames = trial();
        frames[75].seen = Some(75);
        assert_eq!(judge(&frames, PRESS, FIXTURE, TOOL).unwrap().frozen, 670.0);
        frames[228].seen = None;
        assert_eq!(judge(&frames, PRESS, FIXTURE, TOOL).unwrap().frozen, 2200.0);
        frames[229].owner = 0;
        assert_eq!(judge(&frames, PRESS, FIXTURE, TOOL), None);
    }
}
