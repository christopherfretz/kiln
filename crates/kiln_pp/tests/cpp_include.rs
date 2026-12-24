//! [cpp.include] Source file inclusion through the `IncludeResolver` (here `MemoryResolver`).
//!
//! Goldens: `clang++-19 -std=c++26 -E -P` (generated).
#![allow(clippy::needless_raw_string_hashes, clippy::doc_markdown, reason = "generated goldens")]

mod common;

use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::{Interner, Std};
use kiln_pp::{
    IncludeRequest, IncludeResolver, MemoryResolver, PpOptions, Preprocessor, PrintOptions,
    ResolvedInclude, print_preprocessed,
};
use kiln_source::{FileId, InclusionRoot, SourceManager};

/// [cpp.include]/2
#[test]
fn include_quoted_and_angled() {
    let r = MemoryResolver::new().with_header(
        "a.h", r#"in_a
"#,
    );
    common::expect(
        &common::run_with(
            r#"#include "a.h"
#include <a.h>
main
"#,
            r,
            PrintOptions::default(),
            |_| {},
        ),
        r#"in_a
in_a
main
"#,
        &[],
    );
}

/// [cpp.include]/7
#[test]
fn include_macro_name() {
    let r = MemoryResolver::new().with_header(
        "a.h", r#"in_a
"#,
    );
    common::expect(
        &common::run_with(
            r#"#define Q "a.h"
#define A <a.h>
#include Q
#include A
"#,
            r,
            PrintOptions::default(),
            |_| {},
        ),
        r#"in_a
in_a

"#,
        &[],
    );
}

/// [cpp.include]/7
#[test]
fn include_macro_angled_pieces() {
    let r = MemoryResolver::new().with_header(
        "a.h", r#"in_a
"#,
    );
    common::expect(
        &common::run_with(
            r#"#define H(x) <x.h>
#include H(a)
"#,
            r,
            PrintOptions::default(),
            |_| {},
        ),
        r#"
in_a

"#,
        &[],
    );
}

/// [cpp.include]/1
#[test]
fn include_not_found() {
    common::check_diags(
        r#"#include "nope.h"
after
"#,
        r#"
after
"#,
        &[r#"1:10: fatal error: 'nope.h' file not found"#],
    );
}

/// [cpp.include]/1
#[test]
fn include_malformed() {
    common::check_diags(
        r#"#include
#include x
#include <a.h
"#,
        r#"
"#,
        &[
            r#"1:9: error: expected "FILENAME" or <FILENAME>"#,
            r#"2:10: error: expected "FILENAME" or <FILENAME>"#,
            r#"3:14: error: expected '>'"#,
        ],
    );
}

/// [cpp.include]/1
#[test]
fn include_extra_tokens() {
    let r = MemoryResolver::new().with_header(
        "a.h", r#"in_a
"#,
    );
    common::expect(
        &common::run_with(
            r#"#include "a.h" junk
"#,
            r,
            PrintOptions::default(),
            |_| {},
        ),
        r#"in_a

"#,
        &[r#"1:16: warning: extra tokens at end of #include directive"#],
    );
}

/// [cpp.include]/6
///
/// clang prints the -I directory in the path (`"inc/b.h"`); MemoryResolver names the file by its include spelling.
#[test]
fn include_nested() {
    let r = MemoryResolver::new()
        .with_header(
            "a.h",
            r#"a1
#include "b.h"
a2 __LINE__
"#,
        )
        .with_header(
            "b.h",
            r#"b __FILE__
"#,
        );
    common::expect(
        &common::run_with(
            r#"#include "a.h"
main __LINE__
"#,
            r,
            PrintOptions::default(),
            |_| {},
        ),
        r#"a1
b "b.h"
a2 3
main 2
"#,
        &[],
    );
}

/// [cpp.include]/6
#[test]
fn include_guard() {
    let r = MemoryResolver::new().with_header(
        "g.h",
        r#"#ifndef G_H
#define G_H
#define X 1
once
#endif
"#,
    );
    common::expect(
        &common::run_with(
            r#"#include "g.h"
#include "g.h"
X
"#,
            r,
            PrintOptions::default(),
            |_| {},
        ),
        r#"once

1
"#,
        &[],
    );
}

/// [cpp.include]/6
#[test]
fn include_guard_if_not_defined() {
    let r = MemoryResolver::new().with_header(
        "g.h",
        r#"#if !defined(G_H)
#define G_H
#define X 1
once
#endif
"#,
    );
    common::expect(
        &common::run_with(
            r#"#include "g.h"
#include "g.h"
X
"#,
            r,
            PrintOptions::default(),
            |_| {},
        ),
        r#"once

1
"#,
        &[],
    );
}

/// [cpp.include]/6
#[test]
fn include_guard_if_not_paren_defined() {
    let r = MemoryResolver::new().with_header(
        "g.h",
        r#"#if !(defined G_H)
#define G_H
#define X 1
once
#endif
"#,
    );
    common::expect(
        &common::run_with(
            r#"#include "g.h"
#include "g.h"
X
"#,
            r,
            PrintOptions::default(),
            |_| {},
        ),
        r#"once

1
"#,
        &[],
    );
}

/// [cpp.include]/6
#[test]
fn include_guard_tokens_after() {
    let r = MemoryResolver::new().with_header(
        "g.h",
        r#"#ifndef G_H
#define G_H
#define X 1
once
#endif
after
"#,
    );
    common::expect(
        &common::run_with(
            r#"#include "g.h"
#include "g.h"
X
"#,
            r,
            PrintOptions::default(),
            |_| {},
        ),
        r#"once
after
after
1
"#,
        &[],
    );
}

/// [cpp.include]/6
#[test]
fn include_guard_else() {
    let r = MemoryResolver::new().with_header(
        "g.h",
        r#"#ifndef G_H
#define G_H
#define X 1
once
#else
again
#endif
"#,
    );
    common::expect(
        &common::run_with(
            r#"#include "g.h"
#include "g.h"
X
"#,
            r,
            PrintOptions::default(),
            |_| {},
        ),
        r#"once
again
1
"#,
        &[],
    );
}

/// [cpp.include]/6
#[test]
fn include_guard_tokens_before() {
    let r = MemoryResolver::new().with_header(
        "g.h",
        r#"before
#ifndef G_H
#define G_H
#define X 1
#endif
"#,
    );
    common::expect(
        &common::run_with(
            r#"#include "g.h"
#include "g.h"
X
"#,
            r,
            PrintOptions::default(),
            |_| {},
        ),
        r#"before
before
1
"#,
        &[],
    );
}

/// [cpp.include]/6
#[test]
fn include_guard_undefined_between() {
    let r = MemoryResolver::new().with_header(
        "g.h",
        r#"#ifndef G_H
#define G_H
once
#endif
"#,
    );
    common::expect(
        &common::run_with(
            r#"#include "g.h"
#undef G_H
#include "g.h"
X
"#,
            r,
            PrintOptions::default(),
            |_| {},
        ),
        r#"once

once
X
"#,
        &[],
    );
}

/// [cpp.include]/6
#[test]
fn include_macros_visible() {
    let r = MemoryResolver::new().with_header(
        "a.h",
        r#"BEFORE
#define AFTER 2
"#,
    );
    common::expect(
        &common::run_with(
            r#"#define BEFORE 1
#include "a.h"
AFTER
"#,
            r,
            PrintOptions::default(),
            |_| {},
        ),
        r#"
1
2
"#,
        &[],
    );
}

/// [cpp.cond]/1
#[test]
fn include_unterminated_conditional_in_header() {
    let r = MemoryResolver::new().with_header(
        "a.h",
        r#"#if 1
"#,
    );
    common::expect(
        &common::run_with(
            r#"#include "a.h"
#endif
"#,
            r,
            PrintOptions::default(),
            |_| {},
        ),
        r#"
"#,
        &[r#"1:2: error: unterminated conditional directive"#, r#"2:2: error: #endif without #if"#],
    );
}

/// [cpp.include]/1
#[test]
fn include_next() {
    let r = MemoryResolver::new()
        .with_header(
            "a.h",
            r#"first
#include_next <a.h>
"#,
        )
        .with_next_header(
            "nx/a.h",
            r#"second
"#,
        );
    common::expect(
        &common::run_with(
            r#"#include "a.h"
"#,
            r,
            PrintOptions::default(),
            |_| {},
        ),
        r#"first

"#,
        &[r#"2:15: fatal error: 'a.h' file not found"#],
    );
}

/// [cpp.include]/1
#[test]
fn import_directive() {
    let r = MemoryResolver::new().with_header(
        "a.h", r#"in_a
"#,
    );
    common::expect(
        &common::run_with(
            r#"#import "a.h"
#import "a.h"
#include "a.h"
"#,
            r,
            PrintOptions::default(),
            |_| {},
        ),
        r#"in_a

"#,
        &[],
    );
}

/// WP-3863: `#import` skips a file already entered by `#include` (and marks it
/// imported so a later `#include` also skips it); `__has_include` does not
/// count as entering.
#[test]
fn import_after_include_matches_clang() {
    let r = MemoryResolver::new()
        .with_header("b.h", "in_b\n")
        .with_header("g.h", "#ifndef G_H\n#define G_H\nin_g\n#endif\n");
    // #include then #import then #include: enters b.h only once.
    common::expect(
        &common::run_with(
            "#include \"b.h\"\n#import \"b.h\"\n#include \"b.h\"\n",
            r.clone(),
            PrintOptions::default(),
            |_| {},
        ),
        "in_b\n\n",
        &[],
    );
    // Guarded #include, #undef guard, then #import: still skipped.
    common::expect(
        &common::run_with(
            "#include \"g.h\"\n#undef G_H\n#import \"g.h\"\n#include \"g.h\"\n",
            r.clone(),
            PrintOptions::default(),
            |_| {},
        ),
        "in_g\n\n",
        &[],
    );
    // __has_include does not count as entering: #import still enters b.h.
    common::expect(
        &common::run_with(
            "#if __has_include(\"b.h\")\n#endif\n#import \"b.h\"\n#include \"b.h\"\n",
            r,
            PrintOptions::default(),
            |_| {},
        ),
        "in_b\n\n",
        &[],
    );
}

/// [cpp.include]/1
#[test]
fn system_header() {
    let r = MemoryResolver::new().with_system_header(
        "s.h",
        r#"#warning hidden
sys
"#,
    );
    common::expect(
        &common::run_with(
            r#"#include <s.h>
"#,
            r,
            PrintOptions::default(),
            |_| {},
        ),
        r#"
sys

"#,
        &[r#"1:2: warning: hidden"#],
    );
}

/// [cpp.pragma]/1
#[test]
fn pragma_system_header() {
    let r = MemoryResolver::new().with_header(
        "a.h",
        r#"x
#pragma GCC system_header
#warning hidden
y
"#,
    );
    common::expect(
        &common::run_with(
            r#"#include "a.h"
"#,
            r,
            PrintOptions::default(),
            |_| {},
        ),
        r#"x

y

"#,
        &[r#"3:2: warning: hidden"#],
    );
}

/// [cpp.include]/6
#[test]
fn include_depth_line_numbers() {
    let r = MemoryResolver::new().with_header(
        "a.h",
        r#"


in_a
"#,
    );
    common::expect(
        &common::run_with(
            r#"#include "a.h"


main
"#,
            r,
            PrintOptions::default(),
            |_| {},
        ),
        r#"in_a
main
"#,
        &[],
    );
}

/// [cpp.include]/6
#[test]
fn include_last_line_without_newline() {
    let r = MemoryResolver::new().with_header("a.h", r#"in_a"#);
    common::expect(
        &common::run_with(
            r#"#include "a.h"
main
"#,
            r,
            PrintOptions::default(),
            |_| {},
        ),
        r#"in_a
main
"#,
        &[],
    );
}

/// A resolver whose one header is a file the source manager has.
struct One(FileId);

impl IncludeResolver for One {
    fn resolve(&mut self, _: &SourceManager, _: &IncludeRequest) -> Option<ResolvedInclude> {
        Some(ResolvedInclude {
            file: self.0,
            lookup_index: None,
            system: false,
            extern_c: false,
            path: None,
        })
    }
}

/// [cpp.include]: a file entered when no location space is left for an
/// inclusion is read in its buffer's own range. Its chain is cut: it does
/// not end in the main file (spec/source.md "Inclusion chains", WP-6058). A
/// main file that includes itself then has one range for both entries, and
/// its locations do not say which one they are of.
#[test]
fn include_without_location_space_has_an_unknown_chain() {
    let interner = Interner::new();
    for itself in [false, true] {
        let sm = SourceManager::new();
        let text = "#ifndef A\n#define A\n#error first\n#include \"a.h\"\n#else\n\
                    #error second\n#endif\n";
        let main = sm.add_virtual("t.cpp", text.into()).unwrap();
        let header = format!("#error second\n{}\n", " ".repeat(40));
        let header = sm.add_virtual("a.h", header).unwrap();
        let big = sm.add_virtual("big", " ".repeat((1 << 20) - 1)).unwrap();
        while sm.add_inclusion(big, sm.loc(main, 0)).is_ok() {}
        // Leave room for the predefines (none), not for either file.
        let one = sm.add_virtual("one", " ".to_owned()).unwrap();
        let mut last = sm.loc(one, 0);
        while (1 << 31) - last.to_raw() > 30 {
            last = sm.add_inclusion(one, sm.loc(main, 0)).unwrap();
        }
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let mut pp = Preprocessor::new(&sm, &engine, &interner, PpOptions::new(Std::Cxx26));
        pp.set_include_resolver(Box::new(One(if itself { main } else { header })));
        pp.enter_main_file(main);
        let first = sm.inclusion_chain(sm.loc(main, 0));
        assert_eq!(first, (vec![], InclusionRoot::MainFile));
        print_preprocessed(&mut pp, PrintOptions::default(), &mut String::new());
        drop(pp);
        let got: Vec<_> = sink
            .take()
            .iter()
            .map(|d| (d.message.clone(), sm.inclusion_chain(d.span.lo)))
            .collect();
        let first = if itself { InclusionRoot::Unknown } else { InclusionRoot::MainFile };
        let want = [
            ("first".to_owned(), (vec![], first)),
            ("second".to_owned(), (vec![], InclusionRoot::Unknown)),
        ];
        assert_eq!(got, want, "itself: {itself}");
    }
}
