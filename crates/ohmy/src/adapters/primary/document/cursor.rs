//! The CSS `cursor` property as a GPUI cursor.

use gpui::CursorStyle;

/// The GPUI cursor for a computed `cursor` keyword. Keywords GPUI has no cursor for, and
/// `auto` and `default`, are the arrow; `none` is the arrow too, because GPUI cannot hide the
/// pointer over one hitbox.
pub(super) fn from_css(keyword: &str) -> CursorStyle {
    match keyword.trim() {
        "pointer" => CursorStyle::PointingHand,
        "text" => CursorStyle::IBeam,
        "vertical-text" => CursorStyle::IBeamCursorForVerticalLayout,
        "crosshair" => CursorStyle::Crosshair,
        "grab" => CursorStyle::OpenHand,
        "grabbing" => CursorStyle::ClosedHand,
        "not-allowed" | "no-drop" => CursorStyle::OperationNotAllowed,
        "alias" => CursorStyle::DragLink,
        "copy" => CursorStyle::DragCopy,
        "context-menu" => CursorStyle::ContextualMenu,
        "col-resize" => CursorStyle::ResizeColumn,
        "row-resize" => CursorStyle::ResizeRow,
        "ew-resize" => CursorStyle::ResizeLeftRight,
        "ns-resize" => CursorStyle::ResizeUpDown,
        "e-resize" => CursorStyle::ResizeRight,
        "w-resize" => CursorStyle::ResizeLeft,
        "n-resize" => CursorStyle::ResizeUp,
        "s-resize" => CursorStyle::ResizeDown,
        "nwse-resize" | "nw-resize" | "se-resize" => CursorStyle::ResizeUpLeftDownRight,
        "nesw-resize" | "ne-resize" | "sw-resize" => CursorStyle::ResizeUpRightDownLeft,
        _ => CursorStyle::Arrow,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_map_to_gpui_cursors() {
        assert_eq!(from_css("pointer"), CursorStyle::PointingHand);
        assert_eq!(from_css(" text "), CursorStyle::IBeam);
        assert_eq!(from_css("nwse-resize"), CursorStyle::ResizeUpLeftDownRight);
        assert_eq!(from_css("auto"), CursorStyle::Arrow);
        assert_eq!(from_css("zoom-in"), CursorStyle::Arrow);
    }
}
