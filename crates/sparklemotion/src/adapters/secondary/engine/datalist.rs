//! `<datalist>`: the suggestions an `<input>` offers through its `list` attribute.

use crate::domain::ids::NodeId;

use super::document::EngineDocument;

/// One suggestion: an `<option>` of the input's `<datalist>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatalistOption {
    /// The `<option>`.
    pub node: NodeId,
    /// The value it puts in the field: its `value`, or its text.
    pub value: String,
    /// What it shows: its `label`, else its text, else its value.
    pub label: String,
}

/// Text with its runs of white space collapsed to one space.
fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl EngineDocument {
    /// The enabled options of the `<datalist>` an `<input>`'s `list` attribute names, in tree
    /// order. Empty when it names none, or the element is not an input.
    ///
    /// ```
    /// # #[cfg(feature = "document")]
    /// # {
    /// use sparklemotion::adapters::secondary::engine::{EngineDocument, EngineOptions};
    ///
    /// let doc = EngineDocument::from_html(
    ///     "<input id=i list=l><datalist id=l><option value=Rust><option>Go</option></datalist>",
    ///     EngineOptions::default(),
    /// )
    /// .expect("parses");
    /// let i = doc.element_by_id("i").expect("exists");
    /// let values: Vec<String> = doc.datalist_options(i).into_iter().map(|o| o.value).collect();
    /// assert_eq!(values, ["Rust", "Go"]);
    /// # }
    /// ```
    #[must_use]
    pub fn datalist_options(&self, input: NodeId) -> Vec<DatalistOption> {
        if !self.matches(input, "input").unwrap_or(false) {
            return Vec::new();
        }
        let Some(list) = self
            .attribute(input, "list")
            .ok()
            .flatten()
            .and_then(|id| self.element_by_id(id.trim()))
            .filter(|l| self.matches(*l, "datalist").unwrap_or(false))
        else {
            return Vec::new();
        };
        self.query_selector_all("datalist option:not([disabled])")
            .unwrap_or_default()
            .into_iter()
            .filter(|o| self.has_ancestor(*o, list))
            .filter_map(|node| {
                let text = collapse(&self.text_content(node).unwrap_or_default());
                let value = self
                    .attribute(node, "value")
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| text.clone());
                let label = self
                    .attribute(node, "label")
                    .ok()
                    .flatten()
                    .filter(|l| !l.is_empty())
                    .or_else(|| (!text.is_empty()).then(|| text.clone()))
                    .unwrap_or_else(|| value.clone());
                (!value.is_empty()).then_some(DatalistOption { node, value, label })
            })
            .collect()
    }

    fn has_ancestor(&self, node: NodeId, ancestor: NodeId) -> bool {
        let mut current = self.parent_element(node);
        while let Some(p) = current {
            if p == ancestor {
                return true;
            }
            current = self.parent_element(p);
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use crate::adapters::secondary::engine::{EngineDocument, EngineOptions};

    #[test]
    fn options_come_from_the_named_list_only_and_skip_disabled_ones() {
        let doc = EngineDocument::from_html(
            "<input id=i list=l><input id=j><input id=k list=nope>\
             <datalist id=l><option value=a label=Alpha><option disabled value=b>\
             <option>  two\n words </option></datalist>\
             <datalist id=m><option value=other></datalist>",
            EngineOptions::default(),
        )
        .expect("parses");
        let id = |s: &str| doc.element_by_id(s).expect("exists");
        let got: Vec<(String, String)> = doc
            .datalist_options(id("i"))
            .into_iter()
            .map(|o| (o.value, o.label))
            .collect();
        assert_eq!(
            got,
            [
                ("a".to_owned(), "Alpha".to_owned()),
                ("two words".to_owned(), "two words".to_owned())
            ]
        );
        assert_eq!(doc.datalist_options(id("j")), Vec::new());
        assert_eq!(doc.datalist_options(id("k")), Vec::new());
    }
}
