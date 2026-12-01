//! WP-3866: the ranges of the written-reference table (spec/ast.md
//! §18.2, §18.1 "Ranges") through a tooling client's call path, on names
//! written in an included header: `ast.written_refs.iter()`, then
//! `Span::new(sm.spelling_loc(range.lo), sm.spelling_loc(range.hi))`,
//! then `sm.editable_file_range(..)` (spec/source.md "Editable file
//! ranges"). Every range is half-open with `lo <= hi` in one location
//! space, so the call path gives the name's bytes in the header.
//!
//! The defect: a specialization target's range was measured by
//! re-reading the header's text and mapping the end offset back through
//! `SourceManager::loc(file, offset)`, which returns a location in the
//! buffer's own range, not in the inclusion the name was lexed in, so
//! `hi` landed before `lo` ([temp.expl.spec], [temp.spec.partial],
//! [temp.explicit], [cpp.include]).
#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use kiln_ast::written_refs::RefRole;
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_source::Span;

/// A fresh temporary directory, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir()
            .join(format!("kiln-wref-ranges-{name}-{}-{n}", std::process::id()));
        if dir.exists() {
            std::fs::remove_dir_all(&dir).unwrap();
        }
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn write(&self, name: &str, text: &str) -> String {
        let p = self.0.join(name);
        std::fs::write(&p, text).unwrap();
        p.to_str().unwrap().to_owned()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One row as the client sees it: its role, the spelling of its name,
/// the file name (last path component) and the byte range the client's
/// call path gives, and whether the raw range is in order.
#[derive(Debug, PartialEq, Eq)]
struct Row {
    role: RefRole,
    text: String,
    file: String,
    bytes: (u32, u32),
}

/// Parses `main` with the table on and maps every row of role `role`
/// through the client's call path. Panics when a row's raw range is
/// inverted or not in one location space, or the call path drops it.
fn rows(main: &str, role: RefRole) -> Vec<Row> {
    let cl: Vec<String> =
        ["-std=c++26", "-fsyntax-only", main].iter().map(|&s| s.to_owned()).collect();
    let mut o = FrontEndOptions::default();
    o.written_refs = true;
    let r = run_front_end("kiln++", &cl, o, |fe| {
        let sm = fe.sm;
        let mut out = Vec::new();
        for (id, e) in fe.ast.written_refs.iter() {
            let range = e.range;
            // Step 1: the stored range, half-open, in one location space.
            assert!(
                sm.same_entry_distance(range.lo, range.hi).is_some(),
                "row {id:?} ({:?}) range {:?}..{:?} is not ordered in one location space",
                e.role,
                range.lo,
                range.hi
            );
            if e.role != role {
                continue;
            }
            // Step 2: the spelling of each end, monotone.
            let sp = Span::new(sm.spelling_loc(range.lo), sm.spelling_loc(range.hi));
            assert!(sp.lo <= sp.hi, "row {id:?}: spelling {sp:?} inverted");
            // Step 3: the editable file range.
            let (file, b, x) = sm
                .editable_file_range(sp)
                .unwrap_or_else(|| panic!("row {id:?}: {sp:?} has no editable file range"));
            assert!(b < x, "row {id:?}: empty editable range {b}..{x}");
            let text = sm.text(file)[b as usize..x as usize].to_owned();
            let name = sm.file_name(file).rsplit('/').next().unwrap_or_default().to_owned();
            out.push(Row { role: e.role, text, file: name, bytes: (b, x) });
        }
        out
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
    r.value.unwrap()
}

fn row(role: RefRole, text: &str, file: &str, bytes: (u32, u32)) -> Row {
    Row { role, text: text.to_owned(), file: file.to_owned(), bytes }
}

/// The client's report, reduced: the explicit specialization
/// `template <> struct fp<int>` in an included header. Its
/// specialization target is `fp` on line 3 of the header (bytes 113..115:
/// line 3 starts at byte 94, `fp` at column 20).
#[test]
fn spec_target_in_an_included_header() {
    let s = Scratch::new("fp");
    let header = "#pragma once\n\
                  namespace legacy { template <class T> struct fp { static constexpr int v = 0; };\n\
                  template <> struct fp<int> { static constexpr int v = 1; }; }\n";
    s.write("fp.h", header);
    let main = s.write("a.cpp", "#include \"fp.h\"\nstatic_assert(legacy::fp<int>::v == 1);\n");
    let line3 = header.match_indices('\n').nth(1).unwrap().0 as u32 + 1;
    assert_eq!(line3, 94);
    let at = line3 + 19;
    assert_eq!(&header[at as usize..at as usize + 7], "fp<int>");
    assert_eq!(
        rows(&main, RefRole::SpecTarget),
        [row(RefRole::SpecTarget, "fp", "fp.h", (at, at + 2))]
    );
    // The same declaration in the main file.
    let main =
        s.write("b.cpp", &format!("{}static_assert(legacy::fp<int>::v == 1);\n", &header[13..]));
    let at = at - 13;
    assert_eq!(
        rows(&main, RefRole::SpecTarget),
        [row(RefRole::SpecTarget, "fp", "b.cpp", (at, at + 2))]
    );
}

/// Every producer of a specialization target, in a header another
/// header includes (an inclusion's own location range over the
/// header's text): explicit and partial specializations of a class template,
/// explicit instantiation declarations and definitions, explicit
/// specializations of function and variable templates, and an explicit
/// specialization a macro expands to (the shape of a trait-registration
/// macro: the template name is in the macro's body, so its row is in
/// the expansion, and its spelling is the name in the `#define`).
#[test]
fn spec_targets_of_every_producer_in_headers() {
    let s = Scratch::new("producers");
    s.write(
        "t.h",
        "namespace n {\n\
         template <class T> struct C {};\n\
         template <class T> struct C<T*> {};\n\
         template <> struct C<int> {};\n\
         template struct C<long>;\n\
         extern template struct C<short>;\n\
         template <class T> int f(T) { return 0; }\n\
         template <> int f<int>(int) { return 1; }\n\
         template int f<long>(long);\n\
         template <class T> constexpr int v = 0;\n\
         template <> constexpr int v<int> = 1;\n\
         #define IS_SEQ(T) template <> struct C<T> { static const bool flow = true; };\n\
         IS_SEQ(char)\n\
         }\n",
    );
    s.write("g.h", "#ifndef G_H\n#define G_H\n#include \"t.h\"\n#endif\n");
    let main = s.write("m.cpp", "#include \"g.h\"\n#include \"g.h\"\nint x = n::v<int>;\n");
    let got = rows(&main, RefRole::SpecTarget);
    let texts: Vec<(&str, &str)> = got.iter().map(|r| (r.text.as_str(), r.file.as_str())).collect();
    let mut want = vec![("C", "t.h"); 4];
    want.extend([("f", "t.h"), ("f", "t.h"), ("v", "t.h"), ("C", "t.h")]);
    assert_eq!(texts, want, "{got:#?}");
}

/// An operator-function-id and a conversion-function-id whose
/// `operator` a macro spells while the token after it is written in the
/// file (in a header): the name's tokens come from two location spaces,
/// and the recorded range is the file characters from the invocation
/// `OP` through the last token (spec/ast.md §18.2.1,
/// `SourceManager::one_space_range`). A macro end (`operator EQ`) maps
/// the same way.
#[test]
fn operator_names_spelled_partly_by_a_macro() {
    let s = Scratch::new("op");
    let header = "#define OP operator\n\
                  #define EQ ==\n\
                  struct R { bool operator==(const R&) const = default; \
                  operator int() const { return 0; } };\n\
                  bool a = R{}.OP==(R{});\n\
                  bool b = R{}.OP int();\n\
                  auto c = &R::OP==;\n\
                  bool e = R{}.operator EQ(R{});\n";
    s.write("op.h", header);
    let main = s.write("op.cpp", "#include \"op.h\"\n");
    let at = |needle: &str| {
        let b = header.find(needle).unwrap() as u32;
        (b, b + needle.len() as u32)
    };
    assert_eq!(
        rows(&main, RefRole::Member),
        [
            row(RefRole::Member, "OP==", "op.h", at("OP==(R{})")).with_len(4),
            row(RefRole::Member, "OP int", "op.h", at("OP int")),
            row(RefRole::Member, "operator EQ", "op.h", at("operator EQ")),
        ]
    );
    assert_eq!(
        rows(&main, RefRole::Expr),
        [row(RefRole::Expr, "OP==", "op.h", at("OP==;")).with_len(4)]
    );
}

impl Row {
    /// The row with its byte range cut to `n` bytes.
    fn with_len(mut self, n: u32) -> Row {
        self.bytes.1 = self.bytes.0 + n;
        self
    }
}
