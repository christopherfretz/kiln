//! What a written qualified name holds between its component tokens
//! (`qualified_name_gaps`, spec/ast.md §4.3.3, WP-6867; [lex.phases]/2,
//! [lex.comment], [expr.prim.id.qual], [cpp.replace]).
#![forbid(unsafe_code)]

mod scratch;

use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_ast::written_refs::RefRole;
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    NameGap, NameGapError, NameGapInfo, RequalReason, RequalSession, respell_admissible,
};
use kiln_pp::{IncOutcome, Place, PpRecordScope};
use kiln_source::{FileId, Span};
use scratch::scratch;

use NameGap::{Comment, Macro, Other, Splice, WhiteSpace};

type Range = (u32, u32);
type Gaps = Result<Vec<NameGap>, NameGapError>;

const DECLS: &str = "namespace legacy { namespace proj { struct Rec {}; } }\n";

/// Runs the front end on `test.cpp` (with `headers` beside it).
fn unit<T: Send>(
    src: &str,
    headers: &[(&str, &str)],
    flags: &[&str],
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> T {
    let dir = scratch("name-gaps");
    for (name, text) in headers {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let path = dir.join("test.cpp");
    std::fs::write(&path, src).unwrap();
    let mut args = vec!["-std=c++17".to_owned(), "-fsyntax-only".to_owned()];
    args.extend(flags.iter().map(|&f| f.to_owned()));
    args.push(path.to_str().unwrap().to_owned());
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.decl_extents = true;
    // The option asks for a `Full` record, whatever the flags say.
    opts.pp_record = !flags.contains(&"-fkiln-pp-record=structure");
    let report = run_front_end("kiln++", &args, opts, check).unwrap();
    assert_eq!(report.errors, 0, "{:?}\n{src}", report.first_error);
    report.value.expect("no translation unit")
}

fn num(n: usize) -> u32 {
    u32::try_from(n).unwrap()
}

/// The extent of the last `name` in `src`, and the ranges of `parts` in it.
fn ranges(src: &str, name: &str, parts: &[&str]) -> (Range, Vec<Range>) {
    let lo = src.rfind(name).unwrap_or_else(|| panic!("missing {name:?} in {src:?}"));
    let mut at = lo;
    let parts = parts.iter().map(|part| {
        let start = at + src[at..].find(part).unwrap_or_else(|| panic!("missing {part:?}"));
        at = start + part.len();
        (num(start), num(at))
    });
    let parts = parts.collect();
    ((num(lo), num(lo + name.len())), parts)
}

/// Check the range contract on every gap, including in the classification tests.
fn checked(
    fe: &FrontEnd<'_, '_>,
    file: FileId,
    extent: Range,
    parts: &[Range],
    leading: bool,
) -> Result<Vec<NameGapInfo>, NameGapError> {
    let gaps = fe.qualified_name_gaps(file, extent, parts, leading)?;
    let first = usize::from(!leading);
    assert_eq!(gaps.len(), parts.len() - first);
    for (i, gap) in gaps.iter().enumerate() {
        assert_eq!(gap.colons.is_some(), matches!(gap.kind, WhiteSpace | Comment));
        if let Some((lo, hi)) = gap.colons {
            let next = first + i;
            let start = if next == 0 { extent.0 } else { parts[next - 1].1 };
            assert!(start <= lo && hi <= parts[next].0);
            assert_eq!(hi, lo + 2);
            assert_eq!(&fe.sm.text(file).as_bytes()[lo as usize..hi as usize], b"::");
        }
    }
    Ok(gaps)
}

fn kinds(
    fe: &FrontEnd<'_, '_>,
    file: FileId,
    extent: Range,
    parts: &[Range],
    leading: bool,
) -> Gaps {
    Ok(checked(fe, file, extent, parts, leading)?.into_iter().map(|g| g.kind).collect())
}

fn ask(fe: &FrontEnd<'_, '_>, file: FileId, src: &str, name: &str, parts: &[&str]) -> Gaps {
    let (extent, parts) = ranges(src, name, parts);
    let leading = parts[0].0 != extent.0;
    kinds(fe, file, extent, &parts, leading)
}

/// The gaps of the last `name` in the main file `src`.
fn gaps_with(src: &str, flags: &[&str], name: &str, parts: &[&str]) -> Gaps {
    unit(src, &[], flags, |fe| ask(fe, fe.main_file.unwrap(), src, name, parts))
}

#[test]
fn a_name_over_two_lines_holds_white_space_only() {
    let name = "legacy::proj::\n                            Rec";
    let src = format!("{DECLS}void f(void* p) {{\n  auto r = reinterpret_cast<{name}*>(p);\n}}\n");
    let (extent, parts) = ranges(&src, name, &["legacy", "proj", "Rec"]);
    unit(&src, &[], &[], |fe| {
        let gaps = checked(fe, fe.main_file.unwrap(), extent, &parts, false).unwrap();
        assert_eq!(
            gaps[0],
            NameGapInfo { kind: WhiteSpace, colons: Some((parts[0].1, parts[1].0)) }
        );
        let newline = num(src.rfind("::\n").unwrap() + 2);
        assert_eq!(gaps[1], NameGapInfo { kind: WhiteSpace, colons: Some((newline - 2, newline)) });
    });
}

#[test]
fn the_separator_range_preserves_the_text_on_both_sides() {
    let decls = "struct A { struct B {}; }; template<class> struct C : A {};\n";
    for (left, before, after, right, kind) in [
        ("A", " \t", "  ", "B", WhiteSpace),
        ("A", " /* :: */ ", " ", "B", Comment),
        ("A", " ", " // ::\n", "B", Comment),
        ("", "", " \n ", "A", WhiteSpace),
        ("C<int>", " ", "\r\n ", "B", WhiteSpace),
        ("A", "\r\n", "\r\n", "B", WhiteSpace),
    ] {
        let name = format!("{left}{before}::{after}{right}");
        let src = format!("{decls}{name} value;\n");
        let leading = left.is_empty();
        let components = [left, right];
        let (extent, parts) = ranges(&src, &name, &components[usize::from(leading)..]);
        unit(&src, &[], &[], |fe| {
            let gaps = checked(fe, fe.main_file.unwrap(), extent, &parts, leading).unwrap();
            let lo = extent.0 + num(left.len() + before.len());
            assert_eq!(gaps, [NameGapInfo { kind, colons: Some((lo, lo + 2)) }], "{name:?}");
        });
    }
}

/// Step 0: the nearest exported queries do not tell what a gap holds. The
/// written range is `File` for each form, and the respelling query has one
/// refusal for a comment and a splice.
#[test]
fn the_older_queries_do_not_tell_the_gaps_apart() {
    for (between, refused, gap) in
        [("\n    ", false, WhiteSpace), ("/*c*/", true, Comment), ("\\\n", true, Splice)]
    {
        let name = format!("legacy::proj::{between}Rec");
        let src = format!("{DECLS}{name} r;\n");
        unit(&src, &[], &[], |fe| {
            let pp = fe.pp.record().unwrap();
            let file = fe.main_file.unwrap();
            let (extent, _) = ranges(&src, &name, &[]);
            let span = Span::new(fe.sm.loc(file, extent.0), fe.sm.loc(file, extent.1));
            let written = pp.written_range(fe.sm, span).unwrap();
            assert_eq!((written.place, (written.lo, written.hi)), (Place::File, extent));
            let (row, _) = fe
                .ast
                .written_refs
                .iter()
                .find(|(_, r)| r.role != RefRole::Nns && r.range.hi == span.hi)
                .unwrap();
            let session = RequalSession::new(fe.ast, fe.sm, pp, &NsCounterfactual::NONE);
            let same = respell_admissible(&session, row, 0, NsRef::Real(fe.ast.tu), false);
            assert_eq!(same == Err(RequalReason::TriviaInExtent), refused, "{name:?} {same:?}");
            let gaps = ask(fe, file, &src, &name, &["legacy", "proj", "Rec"]);
            assert_eq!(gaps, Ok(vec![WhiteSpace, gap]), "{name:?}");
        });
    }
}

#[test]
fn white_space_comments_and_splices() {
    for (name, first, second) in [
        ("legacy::proj::Rec", WhiteSpace, WhiteSpace),
        ("legacy  :: \t proj\t::\t\tRec", WhiteSpace, WhiteSpace),
        ("legacy\n::\n\nproj::Rec", WhiteSpace, WhiteSpace),
        ("legacy\r\n::proj::\r\n  Rec", WhiteSpace, WhiteSpace),
        ("legacy\x0C::proj::\x0BRec", WhiteSpace, WhiteSpace),
        ("legacy::proj::/* c */Rec", WhiteSpace, Comment),
        ("legacy/**/::proj::Rec", Comment, WhiteSpace),
        ("legacy::proj:: // c\n  Rec", WhiteSpace, Comment),
        ("legacy::proj:: // c\r\n  Rec", WhiteSpace, Comment),
        ("legacy::proj:: /* a::b\n c */ Rec", WhiteSpace, Comment),
        ("legacy::proj:: \\\n  Rec", WhiteSpace, Splice),
        // The splice is directly before the next component's first byte,
        // directly after a component, and inside the `::`.
        ("legacy::proj::\\\nRec", WhiteSpace, Splice),
        ("legacy\\\n::proj::Rec", Splice, WhiteSpace),
        ("legacy:\\\n:proj::Rec", Splice, WhiteSpace),
        ("legacy::proj::\\\r\nRec", WhiteSpace, Splice),
        ("legacy::proj::\\ \t\n Rec", WhiteSpace, Splice),
        // Both: `Splice` comes first, also for a splice in a comment.
        ("legacy::proj:: /*c*/ \\\n Rec", WhiteSpace, Splice),
        ("legacy::proj:: // c \\\n more\n Rec", WhiteSpace, Splice),
        // A splice inside a component is in no gap.
        ("legacy::pr\\\noj::Rec", WhiteSpace, WhiteSpace),
    ] {
        let parts = if name.contains("pr\\") {
            ["legacy", "pr\\\noj", "Rec"]
        } else {
            ["legacy", "proj", "Rec"]
        };
        let src = format!("{DECLS}{name} r;\n");
        assert_eq!(gaps_with(&src, &[], name, &parts), Ok(vec![first, second]), "{name:?}");
    }
}

/// The ranges as the unit's own rows have them: a row's range starts at a
/// splice directly before its token.
#[test]
fn ranges_of_written_rows_are_accepted() {
    for (between, gap) in [("\n  ", WhiteSpace), ("/**/", Comment), ("\\\n", Splice)] {
        let src = format!("{DECLS}legacy::{between}proj::{between}Rec r;\n");
        let lo = num(src.rfind("legacy").unwrap());
        unit(&src, &[], &[], |fe| {
            let file = fe.main_file.unwrap();
            let mut rows: Vec<Range> = fe
                .ast
                .written_refs
                .iter()
                .map(|(_, r)| r.range)
                .map(|r| (fe.sm.offset_of(r.lo).unwrap().1, fe.sm.offset_of(r.hi).unwrap().1))
                .filter(|r| r.0 >= lo)
                .collect();
            rows.sort_unstable();
            rows.dedup();
            assert_eq!(rows.len(), 3, "{rows:?}");
            let gaps = kinds(fe, file, (lo, rows[2].1), &rows, false);
            assert_eq!(gaps, Ok(vec![gap, gap]), "{between:?}");
            // The written range of a row starts after the splice, which is
            // then in the gap's own bytes.
            let pp = fe.pp.record().unwrap();
            let written = rows.iter().map(|&(lo, hi)| {
                let span = Span::new(fe.sm.loc(file, lo), fe.sm.loc(file, hi));
                pp.written_range(fe.sm, span).map(|w| (w.lo, w.hi)).unwrap()
            });
            let written: Vec<Range> = written.collect();
            let text = |i: usize| &src[written[i].1 as usize..written[i + 1].0 as usize];
            assert_eq!([text(0), text(1)], [format!("::{between}"), format!("::{between}")]);
            let gaps = kinds(fe, file, (lo, written[2].1), &written, false);
            assert_eq!(gaps, Ok(vec![gap, gap]), "{between:?}");
        });
    }
}

#[test]
fn a_trigraph_splice_needs_trigraphs() {
    let name = "legacy::proj:: /*c*/ ??/\n Rec";
    let src = format!("{DECLS}{name} r;\n");
    let parts = ["legacy", "proj", "Rec"];
    assert_eq!(gaps_with(&src, &["-trigraphs"], name, &parts), Ok(vec![WhiteSpace, Splice]));
    // Without trigraphs the bytes are the tokens `?`, `?` and `/` (here in
    // an argument that the macro drops), and in a comment its text.
    let src = "#define D(x)\nD(a:: ??/\n b)\n";
    let gaps = |flags: &[&str]| gaps_with(src, flags, "a:: ??/\n b", &["a", "b"]);
    assert_eq!(gaps(&["-trigraphs"]), Ok(vec![Splice]));
    assert_eq!(gaps(&[]), Ok(vec![Other]));
    let name = "legacy::proj:: // ??/\n Rec";
    let src = format!("{DECLS}{name} r;\n");
    assert_eq!(gaps_with(&src, &[], name, &parts), Ok(vec![WhiteSpace, Comment]));
}

#[test]
fn a_leading_colon_colon_has_a_gap_of_its_own() {
    for (name, first) in [
        ("::legacy::proj::Rec", WhiteSpace),
        (":: \n legacy::proj::Rec", WhiteSpace),
        ("::/*c*/legacy::proj::Rec", Comment),
        ("::\\\nlegacy::proj::Rec", Splice),
    ] {
        let src = format!("{DECLS}{name} r;\n");
        let expected = Ok(vec![first, WhiteSpace, WhiteSpace]);
        assert_eq!(gaps_with(&src, &[], name, &["legacy", "proj", "Rec"]), expected, "{name:?}");
    }
    let src = "struct S {};\n::S s;\n";
    assert_eq!(gaps_with(src, &[], "::S", &["S"]), Ok(vec![WhiteSpace]));
    assert_eq!(gaps_with(src, &[], "S s", &["S"]), Ok(vec![]));
}

#[test]
fn a_template_argument_list_is_part_of_its_component() {
    let decls = "template<int, class> struct A { struct C {}; };\nstruct B {};\n";
    for (component, gap, expected) in [
        ("A<1,\n  B>", "::", WhiteSpace),
        // Only the gap counts, not what the argument list holds.
        ("A<1, /*c*/ \\\n B>", "\n  ::", WhiteSpace),
        ("A<1, A<2, B>>", ":: // c\n", Comment),
        ("A<(1 > 2), B\n>", "::\\\n", Splice),
    ] {
        let name = format!("{component}{gap}C");
        let src = format!("{decls}{name} c;\n");
        assert_eq!(gaps_with(&src, &[], &name, &[component, "C"]), Ok(vec![expected]), "{name:?}");
    }
    // A macro in the argument list leaves the ends of the component as
    // written; `template` is a token of the gap or of the component.
    let src = format!("{decls}#define N 1\nA<N, B>::C c;\n");
    assert_eq!(gaps_with(&src, &[], "A<N, B>::C", &["A<N, B>", "C"]), Ok(vec![WhiteSpace]));
    let src = "template<class T> void f() { typename T::template X<int>::Y y; }\n";
    let name = "T::template X<int>::Y";
    let gaps = gaps_with(src, &[], name, &["T", "X<int>", "Y"]);
    assert_eq!(gaps, Ok(vec![Other, WhiteSpace]));
    let gaps = gaps_with(src, &[], name, &["T", "template X<int>", "Y"]);
    assert_eq!(gaps, Ok(vec![WhiteSpace, WhiteSpace]));
}

#[test]
fn a_component_from_a_macro_makes_its_gaps_macro() {
    for (defines, name, parts, expected) in [
        // The middle component is an object-like macro, a call, and a call
        // that puts its argument there.
        ("#define P proj\n", "legacy::P::Rec", ["legacy", "P", "Rec"], [Macro, Macro]),
        ("#define P() proj\n", "legacy::P()::Rec", ["legacy", "P()", "Rec"], [Macro, Macro]),
        ("#define P(x) x\n", "legacy::P(proj)::Rec", ["legacy", "P(proj)", "Rec"], [Macro, Macro]),
        // A caller that has the argument's own bytes still gets `Macro`.
        ("#define P(x) x\n", "legacy::P(proj)::Rec", ["legacy", "proj", "Rec"], [Macro, Macro]),
        ("#define R Rec\n", "legacy::proj::R", ["legacy", "proj", "R"], [WhiteSpace, Macro]),
        // A macro that leaves nothing, or the `::`.
        ("#define E\n", "legacy::proj:: E Rec", ["legacy", "proj", "Rec"], [WhiteSpace, Macro]),
        ("#define C ::\n", "legacy C proj::Rec", ["legacy", "proj", "Rec"], [Macro, WhiteSpace]),
        // The name starts in one argument and goes on after the call.
        ("#define I(x) x\n", "I(legacy::proj)::Rec", ["I(legacy", "proj", "Rec"], [Macro, Macro]),
        // The name of a function-like macro that is not called is a name.
        ("#define proj(x) x\n", "legacy::proj::Rec", ["legacy", "proj", "Rec"], [WhiteSpace; 2]),
    ] {
        let src = format!("{DECLS}{defines}{name} r;\n");
        let gaps = gaps_with(&src, &[], name, &parts);
        assert_eq!(gaps, Ok(expected.to_vec()), "{defines}{name}");
    }
}

#[test]
fn a_whole_name_in_a_macro_argument_is_read_as_text() {
    let parts = ["legacy", "proj", "Rec"];
    for (between, gap) in [("\n ", WhiteSpace), ("/*c*/", Comment), ("\\\n", Splice)] {
        let name = format!("legacy::proj::{between}Rec");
        for defines in [
            "#define I(x) x\n",
            "#define I(x) x a; x\n",
            "#define J(x) x\n#define I(x) J(x)\n",
            // Not delivered at all, and only as a string.
            "#define I(x) int\n",
            "#define I(x) const char *s = #x; int\n",
        ] {
            let src = format!("{DECLS}{defines}I({name}) r;\n");
            let expected = Ok(vec![WhiteSpace, gap]);
            assert_eq!(gaps_with(&src, &[], &name, &parts), expected, "{src}");
        }
    }
    let src = format!("{DECLS}#define P proj\n#define I(x) x\nI(legacy::P::Rec) r;\n");
    let gaps = gaps_with(&src, &[], "legacy::P::Rec", &["legacy", "P", "Rec"]);
    assert_eq!(gaps, Ok(vec![Macro, Macro]));
    let src = format!("{DECLS}#define G(x, y) legacy::x##y::Rec\nG(pr, oj) r;\n");
    let gaps = gaps_with(&src, &[], "pr, oj", &["pr", "oj"]);
    assert_eq!(gaps, Ok(vec![Macro]));
}

#[test]
fn a_name_in_a_replacement_list() {
    let parts = ["legacy", "proj", "Rec"];
    // Expanded or not, the list is one range of the file.
    for r in ["N r;\n", "N r; N s;\n", ""] {
        for (name, gap) in [
            ("legacy::proj:: Rec", WhiteSpace),
            ("legacy::proj::/*c*/Rec", Comment),
            ("legacy::proj:: \\\n  Rec", Splice),
        ] {
            let src = format!("{DECLS}#define N {name}\n{r}");
            let gaps = gaps_with(&src, &[], name, &parts);
            assert_eq!(gaps, Ok(vec![WhiteSpace, gap]), "{src}");
        }
    }
    // A component that is a parameter, an operand of `##`, or a macro
    // itself is not what the program's name has there.
    for (define, name, part, r) in [
        ("N(x)", "legacy::x::Rec", "x", "N(proj) r;\n"),
        ("N(x)", "legacy::x::Rec", "x", ""),
        ("N", "legacy::pr##oj::Rec", "pr##oj", "N r;\n"),
        ("N", "legacy::pr##oj::Rec", "pr##oj", ""),
        ("N", "legacy::P::Rec", "P", "#define P proj\nN r;\n"),
    ] {
        let src = format!("{DECLS}#define {define} {name}\n{r}");
        let gaps = gaps_with(&src, &[], name, &["legacy", part, "Rec"]);
        assert_eq!(gaps, Ok(vec![Macro, Macro]), "{src}");
    }
    // One part in the list and the rest after the directive.
    let src = format!("{DECLS}#define N legacy::proj::\nN Rec r;\n");
    let gaps = gaps_with(&src, &[], "legacy::proj::\nN Rec", &parts);
    assert_eq!(gaps, Ok(vec![WhiteSpace, Macro]));
}

#[test]
fn inclusions_and_other_directives_in_a_gap() {
    let headers = [("sep.inc", "::\n"), ("none.inc", "\n")];
    let parts = ["legacy", "proj", "Rec"];
    for (between, gap) in [
        ("\n#include \"sep.inc\"\n", Macro),
        ("::\n#include \"none.inc\"\n", Macro),
        ("::\n#if 1\n#endif\n", Other),
        ("::\n#if 0\n#endif\n", Other),
        ("::\n#pragma once_more\n", Other),
    ] {
        let name = format!("legacy::proj{between}Rec");
        let src = format!("{DECLS}{name} r;\n");
        unit(&src, &headers, &["-Wno-unknown-pragmas"], |fe| {
            let gaps = ask(fe, fe.main_file.unwrap(), &src, &name, &parts);
            assert_eq!(gaps, Ok(vec![WhiteSpace, gap]), "{name}");
        });
    }
}

#[test]
fn a_header_is_asked_in_each_of_its_readings() {
    let name = "legacy::proj::\n  Rec";
    let header = format!("#ifdef T\n{name} T;\n#endif\n");
    let parts = ["legacy", "proj", "Rec"];
    let find = |fe: &FrontEnd<'_, '_>| {
        fe.sm.file_ids().find(|&id| fe.sm.file_name(id).ends_with("part.inc")).unwrap()
    };
    let include = "#include \"part.inc\"\n";
    let once = format!("{DECLS}{include}#define T a\n{include}");
    let twice = format!("{once}#undef T\n#define T b\n#define proj proj\n{include}");
    let never = format!("{DECLS}{include}");
    for (src, expected) in [
        (once, Ok(vec![WhiteSpace, WhiteSpace])),
        (twice, Ok(vec![Macro, Macro])),
        (never, Err(NameGapError::NotRead)),
    ] {
        unit(&src, &[("part.inc", &header)], &[], |fe| {
            assert_eq!(ask(fe, find(fe), &header, name, &parts), expected, "{src}");
        });
    }
}

#[test]
fn a_byte_order_mark_matters_only_inside_the_gap() {
    // The name is the first thing in the file: a header read in the middle
    // of a declaration.
    let src = format!("{DECLS}\n#include \"name.inc\"\nr;\n");
    for (name, leading, expected) in [
        ("legacy::proj::Rec", false, vec![WhiteSpace, WhiteSpace]),
        ("::legacy::proj::Rec", true, vec![WhiteSpace; 3]),
    ] {
        let header = format!("\u{FEFF}{name}\n");
        unit(&src, &[("name.inc", &header)], &[], |fe| {
            let file =
                fe.sm.file_ids().find(|&id| fe.sm.file_name(id).ends_with("name.inc")).unwrap();
            let parts = ["legacy", "proj", "Rec"];
            assert_eq!(ask(fe, file, &header, name, &parts), Ok(expected));
            // A leading gap that includes the mark contains non-ASCII bytes.
            let (extent, parts) = ranges(&header, name, &parts);
            let whole = kinds(fe, file, (0, extent.1), &parts, leading);
            let refused = Err(NameGapError::Component(0));
            let with_mark = Ok(vec![Other, WhiteSpace, WhiteSpace]);
            assert_eq!(whole, if leading { with_mark } else { refused });
            let cut = kinds(fe, file, (1, extent.1), &parts, true);
            assert_eq!(cut, Err(NameGapError::Extent));
        });
    }
}

#[test]
fn ranges_that_are_no_neighbouring_components() {
    let src = format!("{DECLS}legacy::proj::Rec r; int i = 1 + 2;\n");
    // A skipped component, a second `::`, no `::`, and other tokens.
    let gaps = |name: &str, parts: &[&str]| gaps_with(&src, &[], name, parts);
    assert_eq!(gaps("legacy::proj::Rec", &["legacy", "Rec"]), Ok(vec![Other]));
    assert_eq!(gaps("Rec r", &["Rec", "r"]), Ok(vec![Other]));
    assert_eq!(gaps("1 + 2", &["1", "2"]), Ok(vec![Other]));
    assert_eq!(gaps("proj::Rec r", &["Rec", "r"]), Ok(vec![Other, Other]));
    let twice = "#define T a:: ::b\n";
    assert_eq!(gaps_with(twice, &[], "a:: ::b", &["a", "b"]), Ok(vec![Other]));
}

#[test]
fn bad_ranges_are_refused() {
    use NameGapError::{Component, Extent, NoComponents};
    // `// proj` puts a component's text in a comment.
    let src = format!("{DECLS}/*\u{e9}*/ legacy::proj:: // proj\n Rec r;\n");
    unit(&src, &[], &[], |fe| {
        let file = fe.main_file.unwrap();
        let name = "legacy::proj:: // proj\n Rec";
        let ((lo, hi), parts) = ranges(&src, name, &["legacy", "proj", "Rec"]);
        let [a, b, c] = parts[..] else { unreachable!() };
        let end = num(src.len());
        let accent = num(src.find('\u{e9}').unwrap());
        let comment = num(src.rfind("proj").unwrap());
        let check = |extent, parts: &[Range], leading, expected: Gaps| {
            let gaps = kinds(fe, file, extent, parts, leading);
            assert_eq!(gaps, expected, "{extent:?} {parts:?}");
        };
        check((lo, hi), &[a, b, c], false, Ok(vec![WhiteSpace, Comment]));
        check((lo, hi), &[], false, Err(NoComponents));
        for extent in [(hi, lo), (lo, lo), (lo, end + 1), (u32::MAX, u32::MAX), (accent + 1, hi)] {
            check(extent, &[a, b, c], false, Err(Extent));
        }
        // Descending, overlapping, repeated, empty, reversed.
        check((lo, hi), &[a, c, b], false, Err(Component(2)));
        check((lo, hi), &[a, (a.1 - 1, b.1)], false, Err(Component(1)));
        check((lo, hi), &[a, a], false, Err(Component(1)));
        check((lo, hi), &[a, (b.0, b.0)], false, Err(Component(1)));
        check((lo, hi), &[a, (b.1, b.0)], false, Err(Component(1)));
        // Outside the extent, on either side.
        check((lo, b.1), &[a, b, c], false, Err(Component(2)));
        check((b.0, hi), &[a, b, c], true, Err(Component(0)));
        check((lo, hi), &[a, (b.0, u32::MAX)], false, Err(Component(1)));
        // Not at the extent's start, with no leading `::` announced; and
        // one announced that is not there.
        check((lo, hi), &[b, c], false, Err(Component(0)));
        check((lo, hi), &[a, b, c], true, Ok(vec![Other, WhiteSpace, Comment]));
        // Not whole tokens: cut short, starting late, ending in white
        // space, and text in a comment.
        check((lo, hi), &[a, (b.0, b.1 - 1), c], false, Err(Component(1)));
        check((lo, hi), &[a, (b.0 + 1, b.1), c], false, Err(Component(1)));
        check((lo, hi), &[a, b, (c.0 - 1, c.1)], false, Err(Component(2)));
        check((lo, hi), &[a, (comment, comment + 4), c], false, Err(Component(1)));
    });
}

#[test]
fn a_full_preprocessing_record_is_needed() {
    let name = "legacy::proj::Rec";
    let src = format!("{DECLS}{name} r;\n");
    let parts = ["legacy", "proj", "Rec"];
    unit(&src, &[], &["-fkiln-pp-record=structure"], |fe| {
        assert_eq!(fe.pp.record().unwrap().scope(), PpRecordScope::Structure);
        let gaps = ask(fe, fe.main_file.unwrap(), &src, name, &parts);
        assert_eq!(gaps, Err(NameGapError::NoRecord));
    });
}

#[test]
fn a_restored_header_has_no_complete_record() {
    let name = "legacy::proj::Rec";
    let header = format!("{name} a;\n");
    let src = format!("{DECLS}#include \"part.inc\"\n");
    unit(&src, &[("part.inc", &header)], &[], |fe| {
        let file = fe.sm.file_ids().find(|&id| fe.sm.file_name(id).ends_with("part.inc")).unwrap();
        let parts = ["legacy", "proj", "Rec"];
        assert_eq!(ask(fe, file, &header, name, &parts), Ok(vec![WhiteSpace, WhiteSpace]));
        // Image location materialization marks restored entries partial.
        let pp = fe.pp.record().unwrap();
        let instance = pp.instances_of(file).next().unwrap();
        let IncOutcome::Entered { base } = pp.inc(instance).outcome else {
            panic!("expected an entered instance");
        };
        fe.sm.mark_partial_entries(&[base]);
        assert_eq!(ask(fe, file, &header, name, &parts), Err(NameGapError::NoRecord));
    });
}

#[test]
fn a_unit_without_a_record_has_no_answer() {
    let dir = scratch("name-gaps-no-record");
    let path = dir.join("test.cpp");
    std::fs::write(&path, "struct S {};\nS s;\n").unwrap();
    let args = ["-std=c++17", "-fsyntax-only", path.to_str().unwrap()].map(str::to_owned);
    let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
        fe.qualified_name_gaps(fe.main_file.unwrap(), (13, 14), &[(13, 14)], false)
    });
    assert_eq!(report.unwrap().value, Some(Err(NameGapError::NoRecord)));
}

/// Query the loaded text even when the input contains a lexical error
/// or preprocessing ended at the error limit.
fn byte_unit(
    src: &[u8],
    limit: Option<u32>,
    compat: &str,
    check: impl FnOnce(&FrontEnd<'_, '_>) + Send,
) {
    let dir = scratch("name-gaps-bytes");
    let path = dir.join("test.cpp");
    std::fs::write(&path, src).unwrap();
    let args = ["-std=c++17", "-fsyntax-only", compat, path.to_str().unwrap()].map(str::to_owned);
    let mut opts = FrontEndOptions::default();
    opts.pp_record = true;
    opts.call_on_cut_short = true;
    opts.error_limit = limit;
    run_front_end("kiln++", &args, opts, check).unwrap().value.expect("no translation unit");
}

#[test]
fn skipped_bytes_are_not_white_space() {
    for bytes in [
        "©".as_bytes(),
        "\u{1f600}".as_bytes(),
        "\u{300}".as_bytes(),
        b"\xff",
        "\u{a0}".as_bytes(),
        b"\0",
    ] {
        for (before, after, expected) in [("", "", Other), ("/*", "*/", Comment)] {
            for (prefix, suffix) in [
                ("#define N ", "\n#define S2(x) #x\n#define S(x) S2(x)\nconst char* s = S(N);\n"),
                ("", " r;\n"),
            ] {
                let mut src = format!("{DECLS}{prefix}legacy::proj::{before}").into_bytes();
                src.extend_from_slice(bytes);
                src.extend_from_slice(format!("{after}Rec{suffix}").as_bytes());
                byte_unit(&src, None, "-fclang-compat=22", |fe| {
                    let file = fe.main_file.unwrap();
                    let text = fe.sm.text(file);
                    let name = &text[text.rfind("legacy").unwrap()..text.rfind("Rec").unwrap() + 3];
                    let gaps = ask(fe, file, text, name, &["legacy", "proj", "Rec"]);
                    assert_eq!(gaps, Ok(vec![WhiteSpace, expected]), "{text:?}");
                });
            }
        }
    }
}

#[test]
fn other_bytes_take_precedence_over_a_comment_or_splice() {
    for gap in [" /*c*/ \u{a0}::", "::/**/\0", "::\\\n\u{a0}", " @ ::"] {
        let name = format!("legacy::proj{gap}Rec");
        let src = format!("{DECLS}#define N {name}\n");
        let gaps = gaps_with(&src, &[], &name, &["legacy", "proj", "Rec"]);
        assert_eq!(gaps, Ok(vec![WhiteSpace, Other]), "{name:?}");
    }
}

#[test]
fn a_stopped_record_cannot_rule_out_a_macro() {
    let src = "namespace a { struct R {}; }\na::R r;\nint x = nope1;\nint y = nope2;\nint z;\n";
    byte_unit(src.as_bytes(), Some(1), "-fclang-compat=22", |fe| {
        assert!(fe.pp.record().unwrap().stopped_early());
        let gaps = ask(fe, fe.main_file.unwrap(), src, "a::R", &["a", "R"]);
        assert_eq!(gaps, Err(NameGapError::NoRecord));
    });
}

#[test]
fn an_extent_just_after_a_splice_in_macro_text() {
    let name = "legacy::proj::Rec";
    for src in [
        format!("{DECLS}#define N \\\n{name}\nN r;\n"),
        format!("{DECLS}#define I(x) x\nI(\\\n{name}) r;\n"),
        format!("{DECLS}#define I(x) x\nI(\\\r\n\\\n{name}) r;\n"),
    ] {
        let gaps = gaps_with(&src, &[], name, &["legacy", "proj", "Rec"]);
        assert_eq!(gaps, Ok(vec![WhiteSpace, WhiteSpace]), "{src}");
    }
}

#[test]
fn a_splice_before_leading_colons_is_outside_the_gap() {
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        for splice in ["", "\\\n"] {
            for (prefix, name, suffix, first) in [
                ("#define I(x) x\nI(", "::legacy::proj::Rec", ") r;", WhiteSpace),
                ("int q;", "::/**/legacy::proj::Rec", " r;", Comment),
                ("int q;", "::\u{a0}legacy::proj::Rec", " r;", Other),
            ] {
                let src = format!("{DECLS}{prefix}{splice}{name}{suffix}\n");
                let gaps = gaps_with(&src, &[compat], name, &["legacy", "proj", "Rec"]);
                assert_eq!(gaps, Ok(vec![first, WhiteSpace, WhiteSpace]), "{compat} {src:?}");
            }
        }
    }
}

fn after_trigraph_splices(src: &str) {
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let flags = [compat, "-trigraphs"];
        let gaps = gaps_with(src, &flags, "legacy::proj::Rec", &["legacy", "proj", "Rec"]);
        assert_eq!(gaps, Ok(vec![WhiteSpace, WhiteSpace]), "{compat} {src:?}");
    }
}

#[test]
fn trigraph_splice_before_a_name_in_a_replacement_list() {
    after_trigraph_splices(&format!("{DECLS}#define N ??/\nlegacy::proj::Rec\nN r;\n"));
}

#[test]
fn trigraph_splices_before_a_name_in_a_macro_argument() {
    after_trigraph_splices(&format!(
        "{DECLS}#define I(x) x\nI(??/\n??/ \r\nlegacy::proj::Rec) r;\n"
    ));
}

#[test]
fn offsets_are_in_the_loaded_text() {
    for (bytes, disk) in [(b"\xe9".as_slice(), 69), (b"\xe2\x82", 70), (b"\xf0\x9f\x98", 71)] {
        let mut src = format!("{DECLS}// caf").into_bytes();
        src.extend_from_slice(bytes);
        src.extend_from_slice(b"\nlegacy::proj::Rec r;\n");
        assert_eq!(&src[disk..disk + 2], b"::");
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            byte_unit(&src, None, compat, |fe| {
                let file = fe.main_file.unwrap();
                let text = fe.sm.text(file);
                assert!(text.contains("// caf\u{fffd}\n"));
                let (extent, parts) = ranges(text, "legacy::proj::Rec", &["legacy", "proj", "Rec"]);
                let gaps = checked(fe, file, extent, &parts, false).unwrap();
                assert_eq!(gaps[0].colons, Some((71, 73)));
            });
        }
    }
}

#[test]
fn tokens_are_whole_within_the_extent() {
    let src = format!("{DECLS}legacy::proj::Rec r;\n");
    let gaps = gaps_with(&src, &[], "legacy::proj::Re", &["legacy", "proj", "Re"]);
    assert_eq!(gaps, Ok(vec![WhiteSpace, WhiteSpace]));
}
