//! Running out of graphics memory. wgpu ends the app on any error it was not asked to catch; a
//! phone's GPU shares a few hundred megabytes with everything else, and the textures the app holds
//! grow with every market logo it has shown (each decoded at its full size and kept). So an
//! out-of-memory error lets go of those images instead: they load again, one by one, where they
//! are still shown. A texture that could not be made is invalid, so drawing with it in the next
//! moments is an error too: those, within [`AFTERMATH`] of running short, pass as well. Any other
//! error stays fatal, as wgpu has it, so a real bug still reports.
//!
//! A phone also lets go of them each time the app comes back to the front: its window and
//! surface are made again then, which is when the memory is short.

use eframe::egui;
use eframe::egui_wgpu::wgpu;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Set by the error handler, taken by the next frame.
static SHORT: AtomicBool = AtomicBool::new(false);
/// When the memory last ran out, in milliseconds since the epoch; 0 for never.
static SHORT_AT_MS: AtomicU64 = AtomicU64::new(0);
/// How long after running short an error is taken as its consequence.
const AFTERMATH: Duration = Duration::from_secs(10);

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// Whether an error at `now_ms` follows running short at `short_at_ms`.
fn follows_shortage(short_at_ms: u64, now_ms: u64) -> bool {
    short_at_ms != 0 && now_ms.saturating_sub(short_at_ms) <= AFTERMATH.as_millis() as u64
}

/// Catches `device`'s out-of-memory errors; every other error ends the app as before.
pub fn watch(device: &wgpu::Device) {
    device.on_uncaptured_error(Arc::new(|error| match error {
        wgpu::Error::OutOfMemory { .. } => {
            crate::crash_report::note("graphics memory ran out: loaded images released");
            SHORT_AT_MS.store(now_ms(), Ordering::Relaxed);
            SHORT.store(true, Ordering::Relaxed);
        }
        other if follows_shortage(SHORT_AT_MS.load(Ordering::Relaxed), now_ms()) => {
            crate::crash_report::note(&format!("after running short of graphics memory: {other}"));
        }
        other => panic!("wgpu error: {other}\n"),
    }));
}

/// Lets go of every loaded image when the memory ran out since the last frame, or when `input`
/// brings a phone's app back to the front.
pub fn relieve(ctx: &egui::Context, input: &egui::RawInput) {
    let returned = cfg!(target_os = "android") && returns_to_front(input);
    if SHORT.swap(false, Ordering::Relaxed) || returned {
        ctx.forget_all_images();
        ctx.request_repaint();
    }
}

fn returns_to_front(input: &egui::RawInput) -> bool {
    input
        .events
        .iter()
        .any(|event| matches!(event, egui::Event::WindowFocused(true)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coming_back_to_the_front_is_a_focus_event() {
        let mut input = egui::RawInput::default();
        assert!(!returns_to_front(&input));
        input.events.push(egui::Event::WindowFocused(false));
        assert!(!returns_to_front(&input));
        input.events.push(egui::Event::WindowFocused(true));
        assert!(returns_to_front(&input));
    }

    #[test]
    fn only_errors_soon_after_running_short_pass() {
        assert!(!follows_shortage(0, 5_000));
        assert!(follows_shortage(1_000, 1_000));
        assert!(follows_shortage(1_000, 11_000));
        assert!(!follows_shortage(1_000, 11_001));
    }

    #[test]
    fn running_short_releases_once() {
        let ctx = egui::Context::default();
        SHORT.store(true, Ordering::Relaxed);
        relieve(&ctx, &egui::RawInput::default());
        assert!(!SHORT.load(Ordering::Relaxed));
    }
}
