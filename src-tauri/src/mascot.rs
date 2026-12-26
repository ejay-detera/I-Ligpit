use crate::config::PeekEdge;
use serde::Serialize;

pub const MASCOT_WIDTH: i32 = 104;
pub const MASCOT_HEIGHT: i32 = 110;
pub const TAB_WIDTH: i32 = 64;
pub const TAB_HEIGHT: i32 = 86;
pub const POPOVER_WIDTH: i32 = 360;
pub const POPOVER_HEIGHT: i32 = 448;
pub const EDGE_SNAP_PX: i32 = 10;
pub const UNDOCK_DRAG_THRESHOLD_PX: i32 = 30;
pub const CORNER_MARGIN_PX: i32 = 40;
pub const POPOVER_GAP_PX: i32 = 8;
pub const PATROL_STEP_PX: i32 = 2;
pub const ECHO_POS_GRACE_MS: u64 = 1_000;

pub const GRAVITY_PX_S2: f64 = 2400.0;
pub const TERMINAL_VY: f64 = 1600.0;
pub const MAX_VX: f64 = 900.0;
pub const AIR_DRAG_PER_SEC: f64 = 0.88;
pub const FLOOR_BOUNCE: f64 = 0.30;
pub const WALL_BOUNCE: f64 = 0.45;
pub const SETTLE_VY_THRESHOLD: f64 = 115.0;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum PetState {
    #[default]
    Idle,
    Walking,
    Sitting,
    Dragged,
    Falling,
    Landing,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicsBody {
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicsStepResult {
    pub landed: bool,
    pub bounced: bool,
    pub settled: bool,
    pub hit_wall: bool,
}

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

pub fn floor_y_for(work_area: WorkRect, height: i32) -> i32 {
    (work_area.bottom() - height).max(work_area.y)
}

pub fn default_corner_position(work_area: WorkRect, width: i32, height: i32) -> (i32, i32) {
    let x = (work_area.right() - width - CORNER_MARGIN_PX).max(work_area.x);
    let y = floor_y_for(work_area, height);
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
    _y: i32,
    width: i32,
    _height: i32,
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
    PeekEdge::None
}

pub fn should_undock_from_drag(x: i32, edge: PeekEdge, work_area: WorkRect) -> bool {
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
    let floor_y = floor_y_for(work_area, MASCOT_HEIGHT);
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

pub fn is_programmatic_move_echo(
    lx: i32,
    ly: i32,
    expected_pos: Option<(i32, i32)>,
    now_ms: u64,
    ignore_until_ms: u64,
) -> bool {
    if now_ms <= ignore_until_ms {
        return true;
    }
    if let Some((ex, ey)) = expected_pos
        && now_ms <= ignore_until_ms.saturating_add(ECHO_POS_GRACE_MS)
        && (lx - ex).abs() <= 6
        && (ly - ey).abs() <= 6
    {
        return true;
    }
    false
}

pub fn primary_mouse_vk(swapped: bool) -> i32 {
    if swapped { 0x02 } else { 0x01 }
}

pub fn should_track_user_drag_move(
    is_echo: bool,
    already_dragging: bool,
    mouse_down: bool,
) -> bool {
    !is_echo && (already_dragging || mouse_down)
}

pub fn step_air_physics(
    body: &mut PhysicsBody,
    dt_sec: f64,
    width: i32,
    height: i32,
    work_area: WorkRect,
) -> PhysicsStepResult {
    let mut res = PhysicsStepResult {
        landed: false,
        bounced: false,
        settled: false,
        hit_wall: false,
    };
    if !work_area.is_valid() {
        body.vx = 0.0;
        body.vy = 0.0;
        res.settled = true;
        return res;
    }

    let dt = dt_sec.clamp(0.0, 0.05);
    body.vy = (body.vy + GRAVITY_PX_S2 * dt).clamp(-TERMINAL_VY, TERMINAL_VY);
    body.vx = (body.vx * AIR_DRAG_PER_SEC.powf(dt * 60.0 / 10.0)).clamp(-MAX_VX, MAX_VX);
    body.x += body.vx * dt;
    body.y += body.vy * dt;

    let min_x = work_area.x as f64;
    let max_x = (work_area.right() - width).max(work_area.x) as f64;
    let min_y = work_area.y as f64;
    let floor_y = floor_y_for(work_area, height) as f64;

    if body.x < min_x {
        body.x = min_x;
        body.vx = body.vx.abs() * WALL_BOUNCE;
        res.hit_wall = true;
    } else if body.x > max_x {
        body.x = max_x;
        body.vx = -body.vx.abs() * WALL_BOUNCE;
        res.hit_wall = true;
    }

    if body.y < min_y {
        body.y = min_y;
        body.vy = body.vy.abs() * 0.25;
    }

    if body.y >= floor_y {
        body.y = floor_y;
        let impact_vy = body.vy;
        body.vx *= 0.55;
        if impact_vy > SETTLE_VY_THRESHOLD {
            body.vy = -impact_vy * FLOOR_BOUNCE;
            res.landed = true;
            res.bounced = true;
        } else {
            body.vy = 0.0;
            body.vx = 0.0;
            res.landed = true;
            res.settled = true;
        }
    }

    res
}

pub fn estimate_throw_velocity(samples: &[(u64, i32, i32)]) -> (f64, f64) {
    if samples.len() < 2 {
        return (0.0, 0.0);
    }
    let Some(&(t1, x1, y1)) = samples.last() else {
        return (0.0, 0.0);
    };
    let Some(&(t0, x0, y0)) = samples
        .iter()
        .find(|&&(t, _, _)| t1.saturating_sub(t) <= 130 && t < t1)
    else {
        return (0.0, 0.0);
    };
    let dt = (t1 - t0) as f64 / 1000.0;
    if dt <= 0.005 {
        return (0.0, 0.0);
    }
    let vx = ((x1 - x0) as f64 / dt).clamp(-MAX_VX, MAX_VX);
    let vy = ((y1 - y0) as f64 / dt).clamp(-TERMINAL_VY * 0.6, TERMINAL_VY);
    if !vx.is_finite() || !vy.is_finite() {
        return (0.0, 0.0);
    }
    (vx, vy)
}

fn mix_seed(seed: u64) -> u64 {
    seed.wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407)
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
    // 50ms roam tick -> 80..=180 ticks = 4..=9 seconds of calm standing/sitting
    80 + (mix_seed(seed) % 101) as u16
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

#[cfg(windows)]
pub fn is_left_mouse_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};
    // SAFETY: Plain Win32 queries with no caller-owned pointers.
    unsafe {
        let swapped = GetSystemMetrics(SM_SWAPBUTTON) != 0;
        GetAsyncKeyState(primary_mouse_vk(swapped)) < 0
    }
}

#[cfg(not(windows))]
pub fn is_left_mouse_down() -> bool {
    false
}

#[cfg(windows)]
pub fn clear_stuck_drag_flag(hwnd: windows::Win32::Foundation::HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_EXITSIZEMOVE};
    // SAFETY: Clears tao's latched dragging flag synchronously before start_dragging.
    unsafe {
        let _ = SendMessageW(hwnd, WM_EXITSIZEMOVE, None, None);
    }
}

#[cfg(windows)]
pub fn post_exit_size_move(hwnd: windows::Win32::Foundation::HWND) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_EXITSIZEMOVE};
    // SAFETY: Asynchronous Win32 message ensuring tao clears dragging state after release.
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_EXITSIZEMOVE, WPARAM(0), LPARAM(0));
    }
}

#[cfg(windows)]
pub fn cursor_position_physical() -> Option<(i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut pt = POINT::default();
    // SAFETY: Valid mutable stack POINT pointer.
    unsafe { GetCursorPos(&mut pt) }.ok()?;
    Some((pt.x, pt.y))
}

#[cfg(not(windows))]
pub fn cursor_position_physical() -> Option<(i32, i32)> {
    None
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
    fn default_corner_sits_pixel_flush_on_taskbar_floor() {
        let wa = single_hd();
        let pos = default_corner_position(wa, MASCOT_WIDTH, MASCOT_HEIGHT);
        assert_eq!(pos.0, 1920 - MASCOT_WIDTH - CORNER_MARGIN_PX);
        assert_eq!(pos.1, wa.bottom() - MASCOT_HEIGHT);
    }

    #[test]
    fn air_physics_falls_bounces_without_tunneling_and_settles_on_floor() {
        let wa = single_hd();
        let floor_y = floor_y_for(wa, MASCOT_HEIGHT) as f64;
        let mut body = PhysicsBody {
            x: 800.0,
            y: 20.0,
            vx: 650.0,
            vy: 0.0,
        };

        let mut saw_bounce = false;
        let mut settled = false;
        for _ in 0..300 {
            let res = step_air_physics(&mut body, 0.016, MASCOT_WIDTH, MASCOT_HEIGHT, wa);
            assert!(body.y <= floor_y, "body tunneled below floor: {} > {}", body.y, floor_y);
            assert!(body.x >= wa.x as f64 && body.x <= (wa.right() - MASCOT_WIDTH) as f64);
            if res.bounced {
                saw_bounce = true;
            }
            if res.settled {
                settled = true;
                break;
            }
        }
        assert!(saw_bounce, "expected bounce on high drop");
        assert!(settled, "expected physics body to settle cleanly");
        assert_eq!(body.y, floor_y);
        assert_eq!(body.vy, 0.0);
    }

    #[test]
    fn throw_velocity_clamps_extreme_flicks_and_rejects_short_samples() {
        assert_eq!(estimate_throw_velocity(&[]), (0.0, 0.0));
        assert_eq!(estimate_throw_velocity(&[(100, 10, 10)]), (0.0, 0.0));

        let (vx, vy) = estimate_throw_velocity(&[(100, 0, 500), (120, 5000, -5000)]);
        assert_eq!(vx, MAX_VX);
        assert_eq!(vy, -TERMINAL_VY * 0.6);
    }

    #[test]
    fn programmatic_move_echo_never_cancels_walk_or_fall() {
        assert!(is_programmatic_move_echo(502, 880, Some((500, 880)), 200, 100));
        assert!(is_programmatic_move_echo(999, 100, Some((500, 880)), 100, 250));
        assert!(!is_programmatic_move_echo(620, 400, Some((500, 880)), 300, 200));
        assert!(!is_programmatic_move_echo(502, 880, Some((500, 880)), 1200, 100));
    }

    #[test]
    fn primary_button_respects_swap_and_moved_requires_button_down() {
        assert_eq!(primary_mouse_vk(false), 0x01);
        assert_eq!(primary_mouse_vk(true), 0x02);
        assert!(!should_track_user_drag_move(false, false, false));
        assert!(!should_track_user_drag_move(true, true, true));
        assert!(should_track_user_drag_move(false, false, true));
        assert!(should_track_user_drag_move(false, true, false));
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
            assert!((80..=180).contains(&rest));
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
}
