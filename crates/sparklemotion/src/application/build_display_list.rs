//! Build the display list of a resolved document.

use crate::domain::build_report::DisplayListBuild;
use crate::domain::display_list::DisplayListError;

/// The engine side of display list building.
pub trait DisplayListSource {
    /// The adapter's typed failure.
    type Error;

    /// Builds the display list of the document as the last resolve left it.
    ///
    /// # Errors
    ///
    /// Returns the adapter's error for a document that is stale, poisoned, or over a limit.
    fn build_display_list(&self) -> Result<DisplayListBuild, Self::Error>;
}

/// Why a display list could not be built.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BuildListError<E> {
    /// The engine could not build it.
    #[error("the engine could not build the display list")]
    Source(#[source] E),
    /// The engine returned a list that does not hold together, which is a bug in the adapter.
    #[error("the engine returned an invalid display list: {0}")]
    Invalid(DisplayListError),
}

/// Builds the display list and checks that every font and image it names is in the table, so a
/// paint backend never meets a dangling resource id.
///
/// # Errors
///
/// Returns [`BuildListError::Source`] when the engine fails and [`BuildListError::Invalid`]
/// when an item names a resource the table does not hold.
///
/// ```
/// use sparklemotion::application::build_display_list::{DisplayListSource, build_display_list};
/// use sparklemotion::domain::build_report::DisplayListBuild;
/// use sparklemotion::domain::display_list::DisplayList;
/// use sparklemotion::domain::resources::ResourceTable;
///
/// struct Empty;
/// impl DisplayListSource for Empty {
///     type Error = ();
///     fn build_display_list(&self) -> Result<DisplayListBuild, ()> {
///         Ok(DisplayListBuild {
///             list: DisplayList::default(),
///             resources: ResourceTable::new(),
///             diagnostics: Vec::new(),
///             bindings: Vec::new(),
///             snap: Vec::new(),
///         })
///     }
/// }
///
/// let build = build_display_list(&Empty).expect("builds");
/// assert!(build.list.items().is_empty());
/// ```
pub fn build_display_list<S: DisplayListSource>(
    source: &S,
) -> Result<DisplayListBuild, BuildListError<S::Error>> {
    let build = source
        .build_display_list()
        .map_err(BuildListError::Source)?;
    build
        .list
        .validate_resources(&build.resources)
        .map_err(BuildListError::Invalid)?;
    Ok(build)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::display_list::DisplayList;
    use crate::domain::geometry::{CornerRadii, Rect};
    use crate::domain::ids::{NodeId, ResourceId};
    use crate::domain::image::{ImageFit, ImageItem};
    use crate::domain::item::DisplayItem;
    use crate::domain::resources::ResourceTable;

    struct Fake(Result<DisplayListBuild, &'static str>);
    impl DisplayListSource for Fake {
        type Error = &'static str;
        fn build_display_list(&self) -> Result<DisplayListBuild, &'static str> {
            self.0.clone()
        }
    }

    fn build_with_image() -> DisplayListBuild {
        let item = DisplayItem::Image(ImageItem {
            node: NodeId(1),
            resource: ResourceId(9),
            rect: Rect::default(),
            fit: ImageFit::Fill,
            radii: CornerRadii::ZERO,
        });
        DisplayListBuild {
            list: DisplayList::new(vec![item]).expect("balanced"),
            resources: ResourceTable::new(),
            diagnostics: Vec::new(),
            bindings: Vec::new(),
            snap: Vec::new(),
        }
    }

    #[test]
    fn an_item_with_a_missing_resource_is_refused() {
        let result = build_display_list(&Fake(Ok(build_with_image())));
        assert!(matches!(result, Err(BuildListError::Invalid(_))));
    }

    #[test]
    fn the_adapter_error_passes_through() {
        let result = build_display_list(&Fake(Err("stale")));
        assert_eq!(result, Err(BuildListError::Source("stale")));
    }
}
