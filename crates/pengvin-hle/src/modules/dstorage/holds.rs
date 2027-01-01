//! Reads of streamed textures whose status waits until the card has the texture.
//!
//! On the console the data is in place when the status is written. Here it still has to go to the card, and the handle has to show it. The
//! title puts the texture into its tables as soon as it reads the status, and lists handed over before read those tables while they run:
//! they would draw with the placeholder, or with an image nothing has been copied into. Where the handle already shows a texture, that one
//! stays until the new one takes over, so those reads do not wait.

use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use pengvin_gpu::d3d12x::streamed;

use super::Scheduler;

/// A texture may never come: its handle can be let go meanwhile. The title is told after this long.
const MOST: Duration = Duration::from_millis(250);
/// The title's own submissions take landed textures along. Where none comes in this time, they are sent by themselves.
const ALONE: Duration = Duration::from_millis(1);
const LOOKS_AGAIN: Duration = Duration::from_micros(500);

struct Hold {
    lane: u64,
    seq: u64,
    since: Instant,
    coming: streamed::Coming,
}

static HOLDS: Mutex<Vec<Hold>> = Mutex::new(Vec::new());
static ADDED: Condvar = Condvar::new();

/// If a worker cannot start, retain the original completion behavior. A hold
/// without a worker would have no one to enforce its timeout.
pub(super) fn add(scheduler: &'static Scheduler, lane: u64, seq: u64, coming: streamed::Coming) -> bool {
    static START: OnceLock<bool> = OnceLock::new();
    let running = START.get_or_init(|| {
        let started = std::thread::Builder::new().name("dstorage holds".into()).spawn(move || run(scheduler));
        if let Err(why) = started {
            tracing::error!(%why, "dstorage: no thread for held statuses, falling back to early completion");
            return false;
        }
        true
    });
    if !*running {
        return false;
    }
    HOLDS.lock().unwrap_or_else(|e| e.into_inner()).push(Hold { lane, seq, since: Instant::now(), coming });
    ADDED.notify_one();
    true
}

fn run(scheduler: &'static Scheduler) {
    let mut done = Vec::new();
    loop {
        let mut holds = HOLDS.lock().unwrap_or_else(|e| e.into_inner());
        while holds.is_empty() {
            holds = ADDED.wait(holds).unwrap_or_else(|e| e.into_inner());
        }
        let (mut alone, mut late, mut longest) = (false, 0, Duration::ZERO);
        holds.retain(|hold| {
            let waited = hold.since.elapsed();
            let in_place = hold.coming.in_place();
            if in_place || waited >= MOST {
                done.push((hold.lane, hold.seq));
                if !in_place {
                    (late, longest) = (late + 1, longest.max(waited));
                }
                return false;
            }
            alone |= waited >= ALONE && !hold.coming.shown();
            true
        });
        drop(holds);
        if late != 0 {
            tracing::info!(late, longest_ms = longest.as_millis() as u64, "dstorage: textures told to the title before the card had them");
        }
        if !done.is_empty() {
            let mut lanes = scheduler.lock();
            let wake = done.drain(..).fold(false, |wake, (lane, seq)| lanes.told(lane, seq) | wake);
            drop(lanes);
            if wake {
                scheduler.finished.notify_all();
            }
        }
        if alone {
            streamed::send_waiting();
        }
        std::thread::sleep(LOOKS_AGAIN);
    }
}
