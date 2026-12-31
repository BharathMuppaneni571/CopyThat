//! Keep on top: the popup shrinks to a small icon while it is not used. The
//! icon can be dragged, and grows back when it is clicked. Only the drawing is
//! animated; the system window changes size once, before growing and after
//! shrinking.

use std::time::{Duration, Instant};

use eframe::egui::{Pos2, Rect, Vec2, lerp, pos2, vec2};

use crate::theme;

/// The icon's window, in points: the logo with room to swell.
pub const ICON_SIZE: Vec2 = vec2(52.0, 52.0);
pub const LOGO_SIZE: Vec2 = vec2(44.0, 44.0);
/// The logo's top left corner in the icon's window.
const LOGO_AT: Vec2 = vec2(4.0, 4.0);
/// The disc behind the logo: inside the logo's own ragged outline, so no
/// ring shows around it.
const DISC: f32 = 35.0;
/// The logo in the popup's header (see `PopupUi::header`), where it leaves
/// from, before it fills the icon.
const HEADER_LOGO: Rect = Rect {
    min: pos2(13.0, 17.0),
    max: pos2(41.0, 45.0),
};
/// The space kept between the screen's edges and the icon or window.
pub const EDGE_GAP: f32 = 10.0;
/// An icon dropped this near an edge moves to it.
const EDGE_PULL: f32 = 48.0;
/// How long the icon shows that a copy was saved.
const PULSE_SECS: f32 = 0.6;
/// How long after it opens the system may still move the window by itself.
pub const PLACING: Duration = Duration::from_millis(500);
/// How often to look for a full-screen app over the icon.
pub const FULLSCREEN_CHECK: Duration = Duration::from_secs(1);
/// How long the pointer is away before the window shrinks.
pub const AWAY_DELAY: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    Open,
    Shrinking(Instant),
    Icon,
    /// Waiting for the system window to be full size again.
    Unfolding,
    Growing(Instant),
}

pub struct Dock {
    pub phase: Phase,
    /// The icon's top left corner inside the full window.
    pub icon_at: Vec2,
    /// Where the window opened out of its icon, and where that icon was, in
    /// pixels. None when it opened in the middle of the screen.
    pub grown: Option<([i32; 2], [i32; 2])>,
    pub opened_at: Option<Instant>,
    /// The user moved the window since it opened out of its icon.
    pub moved: bool,
    /// Since when the window is not used.
    pub since: Option<Instant>,
    /// The icon is being dragged: where it was last frame, and whether the
    /// system has taken the pointer for it.
    pub dragged: Option<(Pos2, bool)>,
    /// The icon is moving to the screen's edge: since when, from and to.
    pub settling: Option<(Instant, Pos2, Pos2)>,
    /// No animation: the user turned on Reduce motion here. The system's
    /// setting alone does not count, since the motion shows where the window
    /// went.
    pub still: bool,
    pub hovered: bool,
    /// When a copy was last saved.
    pub pulsed_at: Option<Instant>,
    /// Hidden for a full-screen app, and when to check that next.
    pub tucked: bool,
    pub check_at: Option<Instant>,
}

impl Default for Dock {
    fn default() -> Self {
        Self {
            phase: Phase::Open,
            icon_at: Vec2::ZERO,
            grown: None,
            opened_at: None,
            moved: false,
            since: None,
            dragged: None,
            settling: None,
            still: false,
            hovered: false,
            pulsed_at: None,
            tucked: false,
            check_at: None,
        }
    }
}

impl Dock {
    /// The system window is icon-sized, or about to be full size again.
    pub fn is_icon(&self) -> bool {
        matches!(self.phase, Phase::Icon | Phase::Unfolding)
    }

    /// An icon, or on the way to one.
    pub fn is_away(&self) -> bool {
        self.is_icon() || matches!(self.phase, Phase::Shrinking(_))
    }

    /// `window_at` is in pixels.
    pub fn shrink(&mut self, window_at: Option<[i32; 2]>) {
        self.moved = match (self.grown, window_at) {
            (Some((then, _)), Some(now)) => (0..2).any(|i| (then[i] - now[i]).abs() > 2),
            _ => false,
        };
        if self.moved || self.grown.is_none() {
            self.icon_at = Vec2::ZERO;
        }
        self.since = None;
        self.phase = Phase::Shrinking(Instant::now());
    }

    /// `ready` has been true for `delay`; otherwise how long is left.
    pub fn waited(&mut self, ready: bool, delay: Duration) -> Result<(), Option<Duration>> {
        if !ready {
            self.since = None;
            return Err(None);
        }
        let left = delay.saturating_sub(self.since.get_or_insert_with(Instant::now).elapsed());
        if left.is_zero() {
            self.since = None;
            Ok(())
        } else {
            Err(Some(left))
        }
    }

    /// How far the window is an icon, 0 to 1, and whether it is still moving.
    pub fn progress(&self) -> (f32, bool) {
        let t = |since: Instant| match self.still {
            true => 1.0,
            false => (since.elapsed().as_secs_f32() / theme::NAV_SECS).min(1.0),
        };
        match self.phase {
            Phase::Open => (0.0, false),
            Phase::Icon | Phase::Unfolding => (1.0, false),
            Phase::Shrinking(since) => (theme::spring(t(since)), t(since) < 1.0),
            Phase::Growing(since) => (1.0 - theme::spring(t(since)), t(since) < 1.0),
        }
    }
}

impl Dock {
    /// Where a settling icon is now; None once it has arrived.
    pub fn settled_to(&mut self) -> Option<Pos2> {
        let (since, from, to) = self.settling?;
        let secs = (from.distance(to) / 2000.0).clamp(0.2, 0.45);
        let t = since.elapsed().as_secs_f32() / secs;
        if t >= 1.0 || self.still {
            self.settling = None;
            return Some(to);
        }
        Some(from.lerp(to, theme::ease_out(t)))
    }

    /// How strongly the icon shows a saved copy, 0 to 1; None when it is over.
    pub fn pulse(&mut self) -> Option<f32> {
        let t = self.pulsed_at?.elapsed().as_secs_f32() / PULSE_SECS;
        if t >= 1.0 {
            self.pulsed_at = None;
            return None;
        }
        Some((t * std::f32::consts::PI).sin())
    }

    /// The icon's size, 1 at rest: a little larger under the pointer
    /// (`hover`, 0 to 1), and larger for a moment when a copy is saved.
    pub fn swell(&self, hover: f32, pulse: f32) -> f32 {
        if self.still {
            return 1.0;
        }
        1.0 + 0.06 * hover + 0.12 * pulse
    }
}

/// Where an icon dropped at `icon` belongs: at the edge or corner of `area`
/// it is near or past, else where it is.
pub fn settle(icon: Pos2, area: Rect) -> Pos2 {
    let axis = |at: f32, low: f32, high: f32| {
        if at < low + EDGE_PULL {
            low
        } else if at > high - EDGE_PULL {
            high
        } else {
            at
        }
    };
    let logo = icon + LOGO_AT;
    let area = Rect::from_min_max(area.min, area.max - LOGO_SIZE).shrink(EDGE_GAP);
    pos2(
        axis(logo.x, area.min.x, area.max.x),
        axis(logo.y, area.min.y, area.max.y),
    ) - LOGO_AT
}

/// Where a window (or icon) in `rect` must go to be on the screen `area`
/// nearest to it, after a monitor was unplugged or changed; None if it is.
pub fn bring_back(rect: Rect, area: Rect) -> Option<Pos2> {
    let safe = area.shrink(EDGE_GAP);
    (!area.contains(rect.center())).then(|| rect.min.min(safe.max - rect.size()).max(safe.min))
}

/// Where the full window goes so it fits in `area`, off its edges, and
/// still covers `icon`, so it grows out of it.
pub fn unfold(icon: Pos2, window: Vec2, area: Rect) -> Pos2 {
    let area = area.shrink(EDGE_GAP);
    let logo = icon + LOGO_AT;
    let fits = logo.min(area.max - window).max(area.min);
    fits.max(logo + LOGO_SIZE - window).min(logo)
}

/// The visible card, `e` of the way from the `window` to the disc on `icon`,
/// which is `swell` times its size.
pub fn card(window: Rect, icon: Rect, e: f32, swell: f32) -> Rect {
    let disc = Rect::from_center_size(icon.center(), Vec2::splat(DISC * swell));
    window.lerp_towards(&disc, e)
}

pub fn radius(e: f32, swell: f32) -> u8 {
    lerp(f32::from(theme::window_radius())..=DISC * swell / 2.0, e).round() as u8
}

/// The logo on its way from the header to the icon.
pub fn logo(window: Rect, icon: Rect, e: f32, swell: f32) -> Rect {
    let from = HEADER_LOGO.translate(window.min.to_vec2());
    let to = Rect::from_center_size(icon.center(), LOGO_SIZE * swell);
    from.lerp_towards(&to, e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_unfolds_on_screen_and_over_its_icon() {
        let area = Rect::from_min_max(pos2(0.0, 0.0), pos2(1920.0, 1040.0));
        let window = vec2(520.0, 600.0);
        // Room to the right and below: the logo is the top left corner.
        let free = pos2(100.0, 100.0);
        assert_eq!(unfold(free, window, area), free + LOGO_AT);
        // In the bottom right corner it opens up and to the left.
        let corner = settle(pos2(1900.0, 1000.0), area);
        assert_eq!(corner + LOGO_AT, pos2(1866.0, 986.0));
        assert_eq!(unfold(corner, window, area), pos2(1390.0, 430.0));
        // On the taskbar or half off the screen it still covers the icon.
        for icon in [pos2(900.0, 1035.0), pos2(-20.0, 300.0)] {
            let full = Rect::from_min_size(unfold(icon, window, area), window);
            assert!(full.contains_rect(Rect::from_min_size(icon + LOGO_AT, LOGO_SIZE)));
        }
    }

    #[test]
    fn an_icon_dropped_near_an_edge_goes_to_it() {
        // A second monitor to the left of the main one.
        let area = Rect::from_min_max(pos2(-1000.0, 0.0), pos2(0.0, 800.0));
        let logo_at = |x, y| settle(pos2(x, y) - LOGO_AT, area) + LOGO_AT;
        assert_eq!(logo_at(-970.0, 300.0), pos2(-990.0, 300.0));
        assert_eq!(logo_at(-500.0, 790.0), pos2(-500.0, 746.0));
        assert_eq!(logo_at(-30.0, -20.0), pos2(-54.0, 10.0));
        assert_eq!(logo_at(-500.0, 300.0), pos2(-500.0, 300.0));
    }

    #[test]
    fn what_a_lost_monitor_leaves_off_screen_comes_back() {
        let area = Rect::from_min_max(pos2(0.0, 0.0), pos2(1920.0, 1040.0));
        let icon = |x, y| Rect::from_min_size(pos2(x, y), ICON_SIZE);
        assert_eq!(bring_back(icon(300.0, 300.0), area), None);
        assert_eq!(bring_back(icon(6.0, 982.0), area), None);
        let back = bring_back(icon(3000.0, 500.0), area);
        assert_eq!(back, Some(pos2(1858.0, 500.0)));
        let back = bring_back(icon(-900.0, -900.0), area);
        assert_eq!(back, Some(pos2(10.0, 10.0)));
    }

    #[test]
    fn the_largest_icon_fits_its_window() {
        let dock = Dock::default();
        assert!(LOGO_SIZE.x * dock.swell(1.0, 1.0) <= ICON_SIZE.x);
    }

    #[test]
    fn a_window_dragged_while_open_shrinks_to_its_own_corner() {
        let mut dock = Dock {
            icon_at: vec2(400.0, 0.0),
            grown: Some(([10, 10], [406, 6])),
            ..Default::default()
        };
        dock.shrink(Some([10, 11]));
        assert_eq!((dock.moved, dock.icon_at), (false, vec2(400.0, 0.0)));
        dock.shrink(Some([300, 10]));
        assert_eq!((dock.moved, dock.icon_at), (true, Vec2::ZERO));
    }

    #[test]
    fn waiting_starts_over_when_interrupted() {
        let mut dock = Dock::default();
        let delay = Duration::from_secs(60);
        assert!(matches!(dock.waited(true, delay), Err(Some(_))));
        assert_eq!(dock.waited(false, delay), Err(None));
        assert_eq!(dock.since, None);
        assert_eq!(dock.waited(true, Duration::ZERO), Ok(()));
    }
}
