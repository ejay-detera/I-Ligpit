use crate::config::PeekEdge;

pub const MASCOT_WIDTH: i32 = 144;
pub const MASCOT_HEIGHT: i32 = 152;
pub const TAB_WIDTH: i32 = 52;
pub const TAB_HEIGHT: i32 = 64;
pub const POPOVER_WIDTH: i32 = 360;
pub const POPOVER_HEIGHT: i32 = 448;
pub const EDGE_SNAP_PX: i32 = 8;
pub const UNDOCK_DRAG_THRESHOLD_PX: i32 = 32;
pub const CORNER_MARGIN_PX: i32 = 40;
pub const POPOVER_GAP_PX: i32 = 8;
pub const PATROL_STEP_PX: i32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl WorkRect {
    pub fn right(self) -> i32 {
        self.x + self.width
    }

    pub fn bottom(self) -> i32 {
        self.y + self.height
    }

    pub fn contains_point(self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }

    pub fn is_valid(self) -> bool {
        self.width > 0 && self.height > 0
    }
}

pub fn window_size_for_edge(edge: PeekEdge) -> (i32, i32) {
    match edge {
        PeekEdge::Left | PeekEdge::Right => (TAB_WIDTH, TAB_HEIGHT),
        PeekEdge::None | PeekEdge::Top => (MASCOT_WIDTH, MASCOT_HEIGHT),
    }
}

pub fn default_corner_position(work_area: WorkRect, width: i32, height: i32) -> (i32, i32) {
    let x = (work_area.right() - width - CORNER_MARGIN_PX).max(work_area.x);
    let y = (work_area.bottom() - height - CORNER_MARGIN_PX).max(work_area.y);
    (x, y)
}

pub fn clamp_pos_in_rect(x: i32, y: i32, width: i32, height: i32, rect: WorkRect) -> (i32, i32) {
    let max_x = (rect.right() - width).max(rect.x);
    let max_y = (rect.bottom() - height).max(rect.y);
    (x.clamp(rect.x, max_x), y.clamp(rect.y, max_y))
}

pub fn find_monitor_index(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    work_areas: &[WorkRect],
) -> Option<usize> {
    let cx = x + width / 2;
    let cy = y + height / 2;
    if let Some((idx, _)) = work_areas
        .iter()
        .enumerate()
        .find(|(_, r)| r.is_valid() && r.contains_point(cx, cy))
    {
        return Some(idx);
    }
    work_areas.iter().position(|r| r.is_valid())
}

pub fn clamp_to_work_areas(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    work_areas: &[WorkRect],
) -> (usize, (i32, i32)) {
    let Some(idx) = find_monitor_index(x, y, width, height, work_areas) else {
        return (0, (CORNER_MARGIN_PX, CORNER_MARGIN_PX));
    };
    let rect = work_areas[idx];
    (idx, clamp_pos_in_rect(x, y, width, height, rect))
}

fn has_neighbor_on_side(idx: usize, edge: PeekEdge, work_areas: &[WorkRect]) -> bool {
    let cur = work_areas[idx];
    let tolerance = EDGE_SNAP_PX + 24;
    work_areas.iter().enumerate().any(|(other_idx, other)| {
        if other_idx == idx || !other.is_valid() {
            return false;
        }
        let vertical_overlap = other.y < cur.bottom() && other.bottom() > cur.y;
        match edge {
            PeekEdge::Left => vertical_overlap && (other.right() - cur.x).abs() <= tolerance,
            PeekEdge::Right => vertical_overlap && (other.x - cur.right()).abs() <= tolerance,
            PeekEdge::None | PeekEdge::Top => false,
        }
    })
}

pub fn detect_outer_peek_edge(
    x: i32,
    y: i32,
    width: i32,
    _height: i32,
    idx: usize,
    work_areas: &[WorkRect],
) -> PeekEdge {
    let _ = y;
    let Some(&rect) = work_areas.get(idx) else {
        return PeekEdge::None;
    };
    if !rect.is_valid() {
        return PeekEdge::None;
    }
    if x - rect.x <= EDGE_SNAP_PX && !has_neighbor_on_side(idx, PeekEdge::Left, work_areas) {
        return PeekEdge::Left;
    }
    if rect.right() - (x + width) <= EDGE_SNAP_PX
        && !has_neighbor_on_side(idx, PeekEdge::Right, work_areas)
    {
        return PeekEdge::Right;
    }
    PeekEdge::None
}

pub fn should_undock_from_drag(
    x: i32,
    edge: PeekEdge,
    work_area: WorkRect,
) -> bool {
    match edge {
        PeekEdge::Left => x - work_area.x > UNDOCK_DRAG_THRESHOLD_PX,
        PeekEdge::Right => work_area.right() - (x + TAB_WIDTH) > UNDOCK_DRAG_THRESHOLD_PX,
        PeekEdge::None | PeekEdge::Top => false,
    }
}

pub fn side_tab_position(work_area: WorkRect, edge: PeekEdge, current_y: i32) -> (i32, i32) {
    let min_y = (work_area.y + CORNER_MARGIN_PX).min(work_area.bottom() - TAB_HEIGHT);
    let max_y = (work_area.bottom() - TAB_HEIGHT - CORNER_MARGIN_PX).max(min_y);
    let y = current_y.clamp(min_y, max_y);
    let x = match edge {
        PeekEdge::Left => work_area.x,
        PeekEdge::Right => (work_area.right() - TAB_WIDTH).max(work_area.x),
        PeekEdge::None | PeekEdge::Top => {
            return default_corner_position(work_area, MASCOT_WIDTH, MASCOT_HEIGHT);
        }
    };
    (x, y)
}

pub fn undock_position(work_area: WorkRect, edge: PeekEdge, current_y: i32) -> (i32, i32) {
    let (_, floor_y) = default_corner_position(work_area, MASCOT_WIDTH, MASCOT_HEIGHT);
    let y = current_y.clamp(work_area.y + CORNER_MARGIN_PX, floor_y);
    let x = match edge {
        PeekEdge::Left => work_area.x + CORNER_MARGIN_PX,
        PeekEdge::Right => (work_area.right() - MASCOT_WIDTH - CORNER_MARGIN_PX).max(work_area.x),
        PeekEdge::None | PeekEdge::Top => {
            return default_corner_position(work_area, MASCOT_WIDTH, MASCOT_HEIGHT);
        }
    };
    clamp_pos_in_rect(x, y, MASCOT_WIDTH, MASCOT_HEIGHT, work_area)
}

pub fn anchor_popover(
    mascot_rect: WorkRect,
    pop_w: i32,
    pop_h: i32,
    work_area: WorkRect,
    edge: PeekEdge,
) -> (i32, i32) {
    let raw_x = match edge {
        PeekEdge::Left => work_area.x + TAB_WIDTH + POPOVER_GAP_PX,
        PeekEdge::Right => work_area.right() - TAB_WIDTH - pop_w - POPOVER_GAP_PX,
        PeekEdge::None | PeekEdge::Top => mascot_rect.x + (mascot_rect.width - pop_w) / 2,
    };
    let raw_y = match edge {
        PeekEdge::Left | PeekEdge::Right => mascot_rect.y + (mascot_rect.height - pop_h) / 2,
        PeekEdge::None | PeekEdge::Top => {
            let above = mascot_rect.y - pop_h - POPOVER_GAP_PX;
            if above >= work_area.y {
                above
            } else {
                mascot_rect.bottom() + POPOVER_GAP_PX
            }
        }
    };
    clamp_pos_in_rect(raw_x, raw_y, pop_w, pop_h, work_area)
}

fn mix_seed(seed: u64) -> u64 {
    seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407)
}

pub fn pick_next_roam_waypoint(
    current_x: i32,
    seed: u64,
    width: i32,
    work_area: WorkRect,
) -> i32 {
    if !work_area.is_valid() {
        return CORNER_MARGIN_PX;
    }
    let min_x = work_area.x + CORNER_MARGIN_PX;
    let max_x = (work_area.right() - width - CORNER_MARGIN_PX).max(min_x);
    let span = max_x - min_x;
    if span <= 0 {
        return min_x;
    }
    let r1 = mix_seed(seed);
    let r2 = mix_seed(r1);
    let distance = 120 + (r1 % 320) as i32;
    let prefer_right = r2.is_multiple_of(2);
    let mut target = if prefer_right {
        current_x + distance
    } else {
        current_x - distance
    };
    if target < min_x || target > max_x {
        target = if prefer_right {
            current_x - distance
        } else {
            current_x + distance
        };
    }
    target.clamp(min_x, max_x)
}

pub fn next_rest_ticks(seed: u64) -> u16 {
    // 50ms tick -> 100..=280 ticks = 5..=14 seconds of calm standing
    100 + (mix_seed(seed) % 181) as u16
}

pub fn step_towards_x(current_x: i32, target_x: i32, step: i32) -> (i32, i32, bool) {
    let delta = target_x - current_x;
    if delta.abs() <= step {
        let dir = if delta >= 0 { 1 } else { -1 };
        (target_x, dir, true)
    } else if delta > 0 {
        (current_x + step, 1, false)
    } else {
        (current_x - step, -1, false)
    }
}

#[cfg(windows)]
pub fn is_fullscreen_app_active() -> bool {
    use windows::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE,
        QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    // SAFETY: Win32 API returns a plain enum value with no caller-owned buffers.
    match unsafe { SHQueryUserNotificationState() } {
        Ok(state) => {
            state == QUNS_BUSY
                || state == QUNS_RUNNING_D3D_FULL_SCREEN
                || state == QUNS_PRESENTATION_MODE
        }
        Err(_) => false,
    }
}

#[cfg(not(windows))]
pub fn is_fullscreen_app_active() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn single_hd() -> WorkRect {
        WorkRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1032,
        }
    }

    #[test]
    fn default_corner_sits_fully_visible_above_taskbar() {
        let pos = default_corner_position(single_hd(), MASCOT_WIDTH, MASCOT_HEIGHT);
        assert_eq!(
            pos,
            (
                1920 - MASCOT_WIDTH - CORNER_MARGIN_PX,
                1032 - MASCOT_HEIGHT - CORNER_MARGIN_PX
            )
        );
    }

    #[test]
    fn outer_edge_dock_only_accepts_left_or_right_outer_bezels() {
        let left_mon = WorkRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1032,
        };
        let right_mon = WorkRect {
            x: 1920,
            y: 0,
            width: 1920,
            height: 1032,
        };
        let areas = [left_mon, right_mon];

        assert_eq!(
            detect_outer_peek_edge(1920 - MASCOT_WIDTH - 2, 300, MASCOT_WIDTH, MASCOT_HEIGHT, 0, &areas),
            PeekEdge::None
        );
        assert_eq!(
            detect_outer_peek_edge(1922, 300, MASCOT_WIDTH, MASCOT_HEIGHT, 1, &areas),
            PeekEdge::None
        );
        assert_eq!(
            detect_outer_peek_edge(500, 0, MASCOT_WIDTH, MASCOT_HEIGHT, 0, &areas),
            PeekEdge::None
        );
        assert_eq!(
            detect_outer_peek_edge(4, 300, MASCOT_WIDTH, MASCOT_HEIGHT, 0, &areas),
            PeekEdge::Left
        );
        assert_eq!(
            detect_outer_peek_edge(3840 - MASCOT_WIDTH - 4, 300, MASCOT_WIDTH, MASCOT_HEIGHT, 1, &areas),
            PeekEdge::Right
        );
        assert_eq!(
            detect_outer_peek_edge(40, 300, MASCOT_WIDTH, MASCOT_HEIGHT, 0, &areas),
            PeekEdge::None
        );
    }

    #[test]
    fn side_tab_positions_flush_on_left_and_right_edges_and_undocks_inward() {
        let wa = single_hd();
        assert_eq!(side_tab_position(wa, PeekEdge::Left, -50), (0, CORNER_MARGIN_PX));
        assert_eq!(
            side_tab_position(wa, PeekEdge::Right, 500),
            (wa.right() - TAB_WIDTH, 500)
        );
        assert!(should_undock_from_drag(60, PeekEdge::Left, wa));
        assert!(!should_undock_from_drag(10, PeekEdge::Left, wa));
        let (ux, _) = undock_position(wa, PeekEdge::Right, 500);
        assert_eq!(ux, wa.right() - MASCOT_WIDTH - CORNER_MARGIN_PX);
    }

    #[test]
    fn roam_waypoint_stays_strictly_inside_safe_floor_and_handles_narrow_area() {
        let wa = single_hd();
        let min_x = wa.x + CORNER_MARGIN_PX;
        let max_x = wa.right() - MASCOT_WIDTH - CORNER_MARGIN_PX;
        for seed in 1..60 {
            let wp = pick_next_roam_waypoint(1200, seed, MASCOT_WIDTH, wa);
            assert!(wp >= min_x && wp <= max_x, "waypoint {wp} out of [{min_x}, {max_x}]");
            let rest = next_rest_ticks(seed);
            assert!((100..=280).contains(&rest));
        }

        let narrow = WorkRect {
            x: 0,
            y: 0,
            width: 100,
            height: 200,
        };
        assert_eq!(pick_next_roam_waypoint(0, 42, MASCOT_WIDTH, narrow), CORNER_MARGIN_PX);
    }

    #[test]
    fn popover_anchor_stays_inside_work_area_for_full_and_tab_states() {
        let wa = single_hd();
        let corner = default_corner_position(wa, MASCOT_WIDTH, MASCOT_HEIGHT);
        let p_full = anchor_popover(
            WorkRect {
                x: corner.0,
                y: corner.1,
                width: MASCOT_WIDTH,
                height: MASCOT_HEIGHT,
            },
            POPOVER_WIDTH,
            POPOVER_HEIGHT,
            wa,
            PeekEdge::None,
        );
        assert!(p_full.0 >= wa.x && p_full.0 + POPOVER_WIDTH <= wa.right());
        assert!(p_full.1 >= wa.y && p_full.1 + POPOVER_HEIGHT <= wa.bottom());

        let p_left = anchor_popover(
            WorkRect {
                x: 0,
                y: 400,
                width: TAB_WIDTH,
                height: TAB_HEIGHT,
            },
            POPOVER_WIDTH,
            POPOVER_HEIGHT,
            wa,
            PeekEdge::Left,
        );
        assert_eq!(p_left.0, TAB_WIDTH + POPOVER_GAP_PX);
        assert!(p_left.1 >= wa.y && p_left.1 + POPOVER_HEIGHT <= wa.bottom());
    }

    #[test]
    fn step_towards_x_reports_direction_and_arrival() {
        assert_eq!(step_towards_x(100, 110, 2), (102, 1, false));
        assert_eq!(step_towards_x(100, 99, 2), (99, -1, true));
        assert_eq!(step_towards_x(100, 90, 2), (98, -1, false));
    }
}
