use crate::config::PeekEdge;

pub const MASCOT_WIDTH: i32 = 144;
pub const MASCOT_HEIGHT: i32 = 152;
pub const POPOVER_WIDTH: i32 = 336;
pub const POPOVER_HEIGHT: i32 = 396;
pub const EDGE_SNAP_PX: i32 = 6;
pub const PEEK_VISIBLE_PX: i32 = 34;
pub const CORNER_MARGIN_PX: i32 = 40;
pub const POPOVER_GAP_PX: i32 = 10;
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
    let tolerance = EDGE_SNAP_PX + 12;
    work_areas.iter().enumerate().any(|(other_idx, other)| {
        if other_idx == idx || !other.is_valid() {
            return false;
        }
        let vertical_overlap = other.y < cur.bottom() && other.bottom() > cur.y;
        let horizontal_overlap = other.x < cur.right() && other.right() > cur.x;
        match edge {
            PeekEdge::Left => vertical_overlap && (other.right() - cur.x).abs() <= tolerance,
            PeekEdge::Right => vertical_overlap && (other.x - cur.right()).abs() <= tolerance,
            PeekEdge::Top => horizontal_overlap && (other.bottom() - cur.y).abs() <= tolerance,
            PeekEdge::None => false,
        }
    })
}

pub fn detect_outer_peek_edge(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    idx: usize,
    work_areas: &[WorkRect],
) -> PeekEdge {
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
    if y - rect.y <= EDGE_SNAP_PX && !has_neighbor_on_side(idx, PeekEdge::Top, work_areas) {
        return PeekEdge::Top;
    }
    let _ = height;
    PeekEdge::None
}

pub fn peek_position(
    work_area: WorkRect,
    edge: PeekEdge,
    current_x: i32,
    current_y: i32,
    width: i32,
    height: i32,
    expanded: bool,
) -> (i32, i32) {
    let (clamped_x, clamped_y) = clamp_pos_in_rect(current_x, current_y, width, height, work_area);
    match edge {
        PeekEdge::None => (clamped_x, clamped_y),
        PeekEdge::Left => {
            if expanded {
                (work_area.x, clamped_y)
            } else {
                (work_area.x - (width - PEEK_VISIBLE_PX), clamped_y)
            }
        }
        PeekEdge::Right => {
            if expanded {
                (work_area.right() - width, clamped_y)
            } else {
                (work_area.right() - PEEK_VISIBLE_PX, clamped_y)
            }
        }
        PeekEdge::Top => {
            if expanded {
                (clamped_x, work_area.y)
            } else {
                (clamped_x, work_area.y - (height - PEEK_VISIBLE_PX))
            }
        }
    }
}

pub fn anchor_popover(
    mascot_rect: WorkRect,
    pop_w: i32,
    pop_h: i32,
    work_area: WorkRect,
    edge: PeekEdge,
) -> (i32, i32) {
    let raw_x = match edge {
        PeekEdge::Left => work_area.x + CORNER_MARGIN_PX,
        PeekEdge::Right => work_area.right() - pop_w - CORNER_MARGIN_PX,
        PeekEdge::None | PeekEdge::Top => mascot_rect.right() - pop_w,
    };
    let raw_y = match edge {
        PeekEdge::Top => work_area.y + PEEK_VISIBLE_PX + POPOVER_GAP_PX,
        PeekEdge::Left | PeekEdge::Right => mascot_rect.y + (mascot_rect.height - pop_h) / 2,
        PeekEdge::None => {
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

pub fn patrol_next_x(current_x: i32, dir: i32, width: i32, work_area: WorkRect) -> (i32, i32) {
    let min_x = work_area.x + CORNER_MARGIN_PX;
    let max_x = (work_area.right() - width - CORNER_MARGIN_PX).max(min_x);
    let step_dir = if dir >= 0 { 1 } else { -1 };
    let candidate = current_x + step_dir * PATROL_STEP_PX;
    if candidate <= min_x {
        (min_x, 1)
    } else if candidate >= max_x {
        (max_x, -1)
    } else {
        (candidate, step_dir)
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
    fn default_corner_sits_above_bottom_taskbar_with_margin() {
        let pos = default_corner_position(single_hd(), MASCOT_WIDTH, MASCOT_HEIGHT);
        assert_eq!(pos, (1920 - MASCOT_WIDTH - CORNER_MARGIN_PX, 1032 - MASCOT_HEIGHT - CORNER_MARGIN_PX));
    }

    #[test]
    fn clamp_recovers_offscreen_and_disconnected_monitor_coordinates() {
        let areas = [single_hd()];
        let (idx, pos) = clamp_to_work_areas(5000, -800, MASCOT_WIDTH, MASCOT_HEIGHT, &areas);
        assert_eq!(idx, 0);
        assert_eq!(pos, (1920 - MASCOT_WIDTH, 0));

        let (empty_idx, empty_pos) =
            clamp_to_work_areas(999, 999, MASCOT_WIDTH, MASCOT_HEIGHT, &[]);
        assert_eq!(empty_idx, 0);
        assert_eq!(empty_pos, (CORNER_MARGIN_PX, CORNER_MARGIN_PX));
    }

    #[test]
    fn outer_edge_peek_ignores_shared_inter_monitor_seam() {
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
            detect_outer_peek_edge(1920 - MASCOT_WIDTH - 4, 300, MASCOT_WIDTH, MASCOT_HEIGHT, 0, &areas),
            PeekEdge::None
        );
        assert_eq!(
            detect_outer_peek_edge(1924, 300, MASCOT_WIDTH, MASCOT_HEIGHT, 1, &areas),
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
            detect_outer_peek_edge(20, 300, MASCOT_WIDTH, MASCOT_HEIGHT, 0, &areas),
            PeekEdge::None
        );
    }

    #[test]
    fn popover_anchor_stays_inside_work_area_for_all_edges() {
        let wa = single_hd();
        let corner = default_corner_position(wa, MASCOT_WIDTH, MASCOT_HEIGHT);
        let p_none = anchor_popover(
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
        assert!(p_none.0 >= wa.x && p_none.0 + POPOVER_WIDTH <= wa.right());
        assert!(p_none.1 >= wa.y && p_none.1 + POPOVER_HEIGHT <= wa.bottom());
        assert!(p_none.1 < corner.1);

        let p_top = anchor_popover(
            WorkRect {
                x: 400,
                y: 0,
                width: MASCOT_WIDTH,
                height: MASCOT_HEIGHT,
            },
            POPOVER_WIDTH,
            POPOVER_HEIGHT,
            wa,
            PeekEdge::Top,
        );
        assert!(p_top.1 >= wa.y + PEEK_VISIBLE_PX);
    }

    #[test]
    fn patrol_reverses_cleanly_at_margins() {
        let wa = single_hd();
        let (x_left, d_left) = patrol_next_x(CORNER_MARGIN_PX + 1, -1, MASCOT_WIDTH, wa);
        assert_eq!(x_left, CORNER_MARGIN_PX);
        assert_eq!(d_left, 1);

        let max_x = wa.right() - MASCOT_WIDTH - CORNER_MARGIN_PX;
        let (x_right, d_right) = patrol_next_x(max_x - 1, 1, MASCOT_WIDTH, wa);
        assert_eq!(x_right, max_x);
        assert_eq!(d_right, -1);
    }
}
