//! The scroll snapping rules, as tests.

use super::*;
use crate::domain::geometry::Size;

/// A snap area on the vertical axis, 100 by 100, at y.
fn target(node: u64, y: f32, align: SnapAlign, stop: SnapStop) -> SnapTarget {
    SnapTarget {
        node: NodeId(node),
        x: SnapAlign::None,
        y: align,
        stop,
        area: Rect::from_xywh(0.0, y, 100.0, 100.0),
    }
}

/// A container with a 100 by 100 snapport that snaps on the vertical axis.
fn container(strictness: SnapType, targets: Vec<SnapTarget>) -> SnapContainer {
    SnapContainer {
        node: NodeId(1),
        frame: SpatialId(1),
        snapport: Rect::from_xywh(0.0, 0.0, 100.0, 100.0),
        max: Size::new(Px(1000.0), Px(1000.0)),
        x: SnapType::None,
        y: strictness,
        targets,
    }
}

/// Three areas 100 apart, the middle one marked scroll-snap-stop: always.
fn three(strictness: SnapType) -> SnapContainer {
    container(
        strictness,
        vec![
            target(2, 0.0, SnapAlign::Start, SnapStop::Normal),
            target(3, 100.0, SnapAlign::Start, SnapStop::Always),
            target(4, 200.0, SnapAlign::Start, SnapStop::Normal),
        ],
    )
}

#[test]
fn a_mandatory_container_advances_one_position_per_scroll() {
    let c = container(
        SnapType::Mandatory,
        vec![
            target(2, 0.0, SnapAlign::Start, SnapStop::Normal),
            target(3, 100.0, SnapAlign::Start, SnapStop::Normal),
        ],
    );
    assert_eq!(
        clamp_to_snap(&c, Axis::Y, Px(0.0), Px(10.0), ScrollKind::Relative),
        Px(100.0),
        "a small scroll still advances one position"
    );
    assert_eq!(
        clamp_to_snap(&c, Axis::Y, Px(100.0), Px(90.0), ScrollKind::Relative),
        Px(0.0),
        "and a scroll back goes back one position"
    );
}

#[test]
fn a_mandatory_container_that_has_run_out_of_positions_stays_where_it_is() {
    let c = container(
        SnapType::Mandatory,
        vec![target(2, 0.0, SnapAlign::Start, SnapStop::Normal)],
    );
    assert_eq!(
        clamp_to_snap(&c, Axis::Y, Px(0.0), Px(50.0), ScrollKind::Relative),
        Px(0.0)
    );
}

#[test]
fn an_absolute_scroll_takes_the_nearest_position() {
    let c = three(SnapType::Mandatory);
    assert_eq!(
        clamp_to_snap(&c, Axis::Y, Px(0.0), Px(300.0), ScrollKind::Absolute),
        Px(200.0),
        "the nearest position, whichever way the scroll points"
    );
}

#[test]
fn a_scroll_that_would_pass_an_always_area_stops_at_it() {
    let c = three(SnapType::Mandatory);
    assert_eq!(
        clamp_to_snap(&c, Axis::Y, Px(0.0), Px(300.0), ScrollKind::Relative),
        Px(100.0),
        "the scroll stops at the area it may not pass"
    );
    assert_eq!(
        clamp_to_snap(&c, Axis::Y, Px(0.0), Px(100_000.0), ScrollKind::Relative),
        Px(100.0),
        "and a scroll that goes much further stops there too"
    );
    assert_eq!(
        clamp_to_snap(&c, Axis::Y, Px(0.0), Px(300.0), ScrollKind::Absolute),
        Px(200.0),
        "an absolute scroll does not pass over anything"
    );
}

#[test]
fn an_area_the_container_cannot_reach_is_ignored() {
    let mut c = container(
        SnapType::Mandatory,
        vec![target(2, 200.0, SnapAlign::Start, SnapStop::Normal)],
    );
    // The container scrolls 100 at most, so the area at 200 is out of reach.
    c.max = Size::new(Px(100.0), Px(100.0));
    assert!(
        c.positions(Axis::Y).is_empty(),
        "the position outside the scroll range is not a position"
    );
    assert_eq!(
        clamp_to_snap(&c, Axis::Y, Px(0.0), Px(50.0), ScrollKind::Relative),
        Px(50.0),
        "a mandatory container with nothing to reach does not snap"
    );
}

#[test]
fn an_absolute_scroll_passes_over_the_barrier() {
    let c = three(SnapType::Proximity);
    assert_eq!(
        clamp_to_snap(&c, Axis::Y, Px(0.0), Px(300.0), ScrollKind::Absolute),
        Px(300.0),
        "an absolute scroll goes to the place and does not stop at the barrier"
    );
    assert_eq!(
        clamp_to_snap(&c, Axis::Y, Px(0.0), Px(300.0), ScrollKind::Relative),
        Px(100.0),
        "a relative scroll stops at it"
    );
}

#[test]
fn a_proximity_container_moves_freely_and_rests_on_the_nearest_position() {
    let c = container(
        SnapType::Proximity,
        vec![
            target(2, 0.0, SnapAlign::Start, SnapStop::Normal),
            target(3, 100.0, SnapAlign::Start, SnapStop::Normal),
        ],
    );
    assert_eq!(
        clamp_to_snap(&c, Axis::Y, Px(0.0), Px(10.0), ScrollKind::Relative),
        Px(10.0),
        "a proximity container moves freely while the scroll runs"
    );
    assert_eq!(
        settle(&c, Axis::Y, Px(0.0), Px(10.0)),
        Some(Px(0.0)),
        "and comes back where it came from when it ends near a position"
    );
    assert_eq!(
        settle(&c, Axis::Y, Px(0.0), Px(60.0)),
        Some(Px(100.0)),
        "and takes the next position when it ends nearer that one"
    );
}

#[test]
fn a_mandatory_container_has_nothing_to_settle() {
    let c = container(
        SnapType::Mandatory,
        vec![target(2, 0.0, SnapAlign::Start, SnapStop::Normal)],
    );
    assert_eq!(settle(&c, Axis::Y, Px(0.0), Px(10.0)), None);
}

#[test]
fn a_container_with_no_area_on_an_axis_does_not_snap_on_it() {
    let c = container(
        SnapType::Mandatory,
        vec![SnapTarget {
            node: NodeId(2),
            x: SnapAlign::None,
            y: SnapAlign::None,
            stop: SnapStop::Normal,
            area: Rect::from_xywh(0.0, 0.0, 100.0, 100.0),
        }],
    );
    assert_eq!(
        clamp_to_snap(&c, Axis::Y, Px(0.0), Px(50.0), ScrollKind::Relative),
        Px(50.0)
    );
    assert_eq!(settle(&c, Axis::Y, Px(0.0), Px(50.0)), None);
}

#[test]
fn the_two_axes_snap_independently() {
    let mut c = container(
        SnapType::Mandatory,
        vec![SnapTarget {
            node: NodeId(2),
            x: SnapAlign::Start,
            y: SnapAlign::Start,
            stop: SnapStop::Normal,
            area: Rect::from_xywh(100.0, 100.0, 100.0, 100.0),
        }],
    );
    c.x = SnapType::Mandatory;
    assert_eq!(
        clamp_to_snap(&c, Axis::X, Px(0.0), Px(10.0), ScrollKind::Relative),
        Px(100.0)
    );
    assert_eq!(
        clamp_to_snap(&c, Axis::Y, Px(0.0), Px(10.0), ScrollKind::Relative),
        Px(100.0)
    );
}

#[test]
fn a_padded_snapport_moves_the_positions() {
    let mut c = container(
        SnapType::Mandatory,
        vec![
            target(2, 0.0, SnapAlign::Start, SnapStop::Normal),
            target(3, 100.0, SnapAlign::Start, SnapStop::Normal),
        ],
    );
    // The snapport starts 20px down and is 80px tall.
    c.snapport = Rect::from_xywh(0.0, 20.0, 100.0, 80.0);
    let positions = c.positions(Axis::Y);
    assert_eq!(
        positions.len(),
        1,
        "the first area cannot reach the start of the snapport"
    );
    assert_eq!(
        positions[0].0,
        Px(80.0),
        "and the second sits at the start of the snapport"
    );
}

#[test]
fn a_centred_area_sits_in_the_middle_of_a_padded_snapport() {
    let mut c = container(
        SnapType::Mandatory,
        vec![target(2, 200.0, SnapAlign::Center, SnapStop::Normal)],
    );
    c.snapport = Rect::from_xywh(0.0, 20.0, 100.0, 80.0);
    // The area spans 200 to 300, its centre is 250, and the snapport's centre is 20 + 40.
    assert_eq!(
        clamp_to_snap(&c, Axis::Y, Px(0.0), Px(0.0), ScrollKind::Absolute),
        Px(190.0)
    );
}

#[test]
fn a_centred_area_sits_in_the_middle_of_the_snapport() {
    let c = container(
        SnapType::Mandatory,
        vec![target(2, 200.0, SnapAlign::Center, SnapStop::Normal)],
    );
    // The area spans 200 to 300, its centre is 250, and the snapport centre is 50.
    assert_eq!(
        clamp_to_snap(&c, Axis::Y, Px(0.0), Px(0.0), ScrollKind::Absolute),
        Px(200.0)
    );
}

#[test]
fn an_area_aligned_to_the_end_sits_at_the_end_of_the_snapport() {
    let c = container(
        SnapType::Mandatory,
        vec![target(2, 200.0, SnapAlign::End, SnapStop::Normal)],
    );
    // The area ends at 300, and the snapport ends 100 after it starts.
    assert_eq!(
        clamp_to_snap(&c, Axis::Y, Px(0.0), Px(0.0), ScrollKind::Absolute),
        Px(200.0)
    );
}
