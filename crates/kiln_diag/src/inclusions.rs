//! Through which `#include` directives a caret's file was entered
//! (`spec/diag.md` §10.7, WP-6058).

use kiln_source::{InclusionRoot, Loc, SourceManager};

use crate::physical::PhysicalLoc;

/// Where the chain of `#include` directives of a diagnostic or note
/// ([`crate::DiagRecord::inclusions`]) ends. Only [`Self::MainFile`]
/// means the main file: a chain that is cut or unknown never reads so.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum InclusionEnd {
    /// The chain is complete: its outermost directive is in the main file
    /// or, without a directive, the caret is.
    MainFile,
    /// The chain is complete: its outermost file was entered by an
    /// `-include` or `-imacros` of the command line, or is the header of
    /// the precompiled header it names (whether its snapshot was restored
    /// or the header was read as text). An `-include <h>` for which a
    /// `<h>.pch` was found and used is a precompiled header too.
    CommandLine {
        /// The file name as given to `-include` or `-imacros`. For a
        /// precompiled header, the name of the header it was built from:
        /// not its `.pch`, and not the `<h>` of an `-include` that found it.
        header: String,
    },
    /// The chain may go on: the outermost file known was not entered by a
    /// directive this run saw (a module file, a header unit, a buffer of
    /// the compiler), or a directive's position is not known.
    Unknown,
    /// The diagnostic has no location.
    NoLocation,
}

impl InclusionEnd {
    /// The value of the JSON object's `inclusion_end`.
    pub(crate) fn json_name(&self) -> &'static str {
        match self {
            InclusionEnd::MainFile => "main_file",
            InclusionEnd::CommandLine { .. } => "command_line",
            InclusionEnd::Unknown => "unknown",
            InclusionEnd::NoLocation => "no_location",
        }
    }
}

/// The directives' `#`s (innermost first) and the end of the chain for
/// the caret at the file location `loc`; an invalid `loc` has none.
pub(crate) fn inclusions_of(sm: &SourceManager, loc: Loc) -> (Vec<PhysicalLoc>, InclusionEnd) {
    if !loc.is_valid() {
        return (Vec::new(), InclusionEnd::NoLocation);
    }
    let (hashes, root) = sm.inclusion_chain(loc);
    let mut out = Vec::with_capacity(hashes.len());
    for hash in hashes {
        // A recorded copy that the disk no longer matches gives no
        // position (as `Physical::NoLocation`), so the chain is cut there.
        let Some((file, offset)) = sm.offset_of(hash).filter(|&(f, _)| sm.file_matches_disk(f))
        else {
            return (out, InclusionEnd::Unknown);
        };
        out.push(PhysicalLoc { file, path: sm.file_name(file).to_owned(), offset });
    }
    let end = match root {
        InclusionRoot::MainFile => InclusionEnd::MainFile,
        InclusionRoot::CommandLine(name) => match command_line_header(sm, name) {
            Some(header) => InclusionEnd::CommandLine { header },
            None => InclusionEnd::Unknown,
        },
        InclusionRoot::Unknown => InclusionEnd::Unknown,
    };
    (out, end)
}

/// The file name of the predefines' `#include "name"` whose header name is
/// at `name` (`\\` and `\"` escaped there; `<name>` when a library caller
/// wrote its own predefines).
fn command_line_header(sm: &SourceManager, name: Loc) -> Option<String> {
    let (file, offset) = sm.offset_of(name)?;
    let line = sm.text(file).get(offset as usize..)?.lines().next()?.trim_end();
    if let Some(angled) = line.strip_prefix('<') {
        return angled.strip_suffix('>').map(str::to_owned);
    }
    let quoted = line.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(quoted.len());
    let mut chars = quoted.chars();
    while let Some(c) = chars.next() {
        out.push(if c == '\\' { chars.next()? } else { c });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The name in the predefines' line, as the option had it.
    #[test]
    fn the_header_of_a_predefines_line() {
        let header = |name: &str| {
            let sm = SourceManager::new();
            let text = format!("#include {name}\nint next;\n");
            let f = sm.add_virtual("<built-in>", text).unwrap();
            command_line_header(&sm, sm.loc(f, 9))
        };
        assert_eq!(header(r#""d/a.h""#).as_deref(), Some("d/a.h"));
        // `\\` and `\"` are escaped there.
        assert_eq!(header(r#""d\\a \"b\".h""#).as_deref(), Some(r#"d\a "b".h"#));
        assert_eq!(header("<d/a.h>").as_deref(), Some("d/a.h"));
        // Nothing is an escape between angle brackets.
        assert_eq!(header(r"<d\\a.h>").as_deref(), Some(r"d\\a.h"));
        for odd in [r#""a.h"#, "<a.h", "NAME"] {
            assert_eq!(header(odd), None, "{odd}");
        }
    }
}
