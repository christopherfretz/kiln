//! The macro definition witness a test expects, computed from the source
//! text alone (WP-5418, spec/ast.md "Placement certificates"). Shared by
//! the `ns_requal` and `ns_requal_in_place` tests.

use std::path::Path;

use kiln_driver::MacroDefinitionWitness;
use kiln_source::hash::content_hash;

/// The witness a `#define` on the line holding byte `site` of `text` (the
/// contents of `path`) must have; `None` when that line is not a
/// `#define` (file or argument text).
pub fn expected(path: &Path, text: &str, site: usize) -> Option<MacroDefinitionWitness> {
    let start = text[..site].rfind('\n').map_or(0, |n| n + 1);
    let end = text[site..].find('\n').map_or(text.len(), |n| site + n);
    if !text[start..].starts_with("#define ") {
        return None;
    }
    let name = start + "#define ".len();
    Some(MacroDefinitionWitness {
        path: std::fs::canonicalize(path).unwrap(),
        file_len: u32::try_from(text.len()).unwrap(),
        file_hash: content_hash(text.as_bytes()),
        define_offset: u32::try_from(start).unwrap(),
        name_offset: u32::try_from(name).unwrap(),
        content_id: content_hash(&text.as_bytes()[name..end]),
    })
}
