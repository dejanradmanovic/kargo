//! Writing a dependency into the manifest, format-preserving and in order.

use toml_edit::{DocumentMut, Item, Table, Value};

/// Put `key = value` into the table at `path`, keeping the table sorted.
///
/// The manifest reference says every map in the manifest is stored sorted, and
/// appending broke that: nine `kargo add` calls left `[dependencies]` in call
/// order, so the section drifted and later diffs were noisier than the change
/// that caused them. Sorting the one table that was touched keeps the promise
/// without reflowing the rest of the file.
pub(super) fn insert(doc: &mut DocumentMut, path: &[&str], key: &str, value: &str) {
    let Some(table) = table_at(doc, path) else {
        return;
    };

    table.insert(key, Item::Value(Value::from(value)));
    table.sort_values();
}

// Creates the tables along the way, so a section the manifest does not have
// yet is not a failure.
fn table_at<'doc>(doc: &'doc mut DocumentMut, path: &[&str]) -> Option<&'doc mut Table> {
    let mut current = doc.as_table_mut();
    for &key in path {
        if !current.contains_key(key) {
            current.insert(key, Item::Table(Table::new()));
        }
        current = match current.get_mut(key) {
            Some(Item::Table(table)) => table,
            _ => return None,
        };
    }
    Some(current)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(content: &str) -> DocumentMut {
        content.parse().expect("the fixture is valid TOML")
    }

    #[test]
    fn a_dependency_lands_in_alphabetical_order_rather_than_at_the_end() {
        let mut doc = document("[dependencies]\nalpha = \"g:alpha:1\"\nzulu = \"g:zulu:1\"\n");

        insert(&mut doc, &["dependencies"], "mike", "g:mike:1");

        let rendered = doc.to_string();
        let order: Vec<&str> = ["alpha", "mike", "zulu"]
            .into_iter()
            .filter(|name| rendered.contains(*name))
            .collect();
        assert_eq!(order, vec!["alpha", "mike", "zulu"], "all three are present");
        assert!(
            rendered.find("alpha").unwrap() < rendered.find("mike").unwrap()
                && rendered.find("mike").unwrap() < rendered.find("zulu").unwrap(),
            "appending would have put mike last, which is what made later diffs noisy:\n{rendered}"
        );
    }

    #[test]
    fn a_missing_table_is_created() {
        let mut doc = document("[package]\nname = \"test\"\n");

        insert(&mut doc, &["target", "jvm", "dependencies"], "lib", "g:lib:1");

        let rendered = doc.to_string();
        assert!(
            rendered.contains("[target.jvm.dependencies]") && rendered.contains("g:lib:1"),
            "the nested table has to be created rather than silently dropped:\n{rendered}"
        );
    }

    /// The edit is format-preserving, which is the reason `toml_edit` is here
    /// at all. Sorting must not cost the comments.
    #[test]
    fn sorting_keeps_the_comments_attached_to_their_entries() {
        let mut doc = document(
            "# the section itself\n[dependencies]\n\
             # why zulu is pinned\nzulu = \"g:zulu:1\"\n",
        );

        insert(&mut doc, &["dependencies"], "alpha", "g:alpha:1");

        let rendered = doc.to_string();
        assert!(
            rendered.contains("# the section itself"),
            "the section comment survives:\n{rendered}"
        );
        assert!(
            rendered.contains("# why zulu is pinned"),
            "and so does the one explaining an entry:\n{rendered}"
        );
    }

    #[test]
    fn re_adding_a_key_replaces_its_value_in_place() {
        let mut doc = document("[dependencies]\nlib = \"g:lib:1.0.0\"\n");

        insert(&mut doc, &["dependencies"], "lib", "g:lib:2.0.0");

        let rendered = doc.to_string();
        assert!(
            rendered.contains("g:lib:2.0.0") && !rendered.contains("g:lib:1.0.0"),
            "re-adding is how a version is bumped, so the old one has to go:\n{rendered}"
        );
    }

    /// A key whose name collides with an existing non-table item cannot be
    /// descended into. Returning rather than panicking leaves the manifest for
    /// the user to fix.
    #[test]
    fn a_path_through_a_non_table_leaves_the_document_alone() {
        let mut doc = document("dependencies = \"not a table\"\n");
        let before = doc.to_string();

        insert(&mut doc, &["dependencies", "nested"], "lib", "g:lib:1");

        assert_eq!(doc.to_string(), before, "nothing was written over");
    }
}
