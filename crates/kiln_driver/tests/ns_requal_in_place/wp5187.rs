//! Exact replay of a type using-declarator in an opening split (WP-5187).

use kiln_ast::lookup::{LookupKind, NsLookupResult};
use kiln_ast::names::DeclName;
use kiln_driver::{OpeningWrapSegment, SplitSide, respell_admissible};
use kiln_source::symbol::Symbol;

use super::member::clang;
use super::*;

fn answer(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    names: &[&str],
) -> Vec<Result<Vec<Symbol>, RequalReason>> {
    let ast = fe.ast;
    let edited = opening(fe, "main.cpp", "legacy");
    let session = RequalSession::with_split_segments(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[edited],
        &[OpeningWrapSegment { opening: edited, start: None, end: None, side: SplitSide::Moved }],
        ast.symbols().intern("mason"),
        &[],
    )
    .unwrap();
    answers(fe, &session, source, names)
}

fn answers(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    source: &str,
    names: &[&str],
) -> Vec<Result<Vec<Symbol>, RequalReason>> {
    let ast = fe.ast;
    let original = NamespaceLookupAt::new(ast, fe.sm, &NsCounterfactual::NONE).unwrap();
    names
        .iter()
        .map(|&spelling| {
            let name = spelling.split_once("::").unwrap().0;
            let offset = u32::try_from(source.find(spelling).unwrap()).unwrap();
            let at = fe.sm.loc(fe.main_file.unwrap(), offset);
            let refs = &ast.written_refs;
            let (id, row) = refs
                .iter()
                .find(|(_, row)| row.range.lo == at && row.role == RefRole::Nns)
                .unwrap_or_else(|| panic!("missing nested name {name}"));
            let before = original
                .lookup(
                    at,
                    row.enclosing.unwrap(),
                    &[],
                    false,
                    DeclName::ident(ast.symbols().intern(name)),
                    LookupKind::Nested,
                )
                .unwrap()
                .unwrap();
            let NsLookupResult::Found(found) = before.found else {
                panic!("missing original binding for {name}: {before:?}");
            };
            assert!(matches!(found.as_slice(), [entry] if ast.shadow_using(entry.found).is_some()));
            respell_admissible(session, id, 0, NsRef::Real(ast.tu), false)
        })
        .collect()
}

#[test]
fn retained_imported_type_heads_keep_their_spelling() {
    let header = "namespace legacy::sys::path {
enum class Style { value = 7 };
struct Class { static constexpr int value = 3; };
typedef Class Alias;
}
";
    for (holder, call) in [("namespace {", "check()"), ("namespace named {", "named::check()")] {
        let source = format!(
            "#include \"lookup.h\"
{holder}
using legacy::sys::path::Style;
using ::legacy::sys::path::Class;
using legacy::sys::path::Alias;
int check() {{ return int(Style::value) + Class::value + Alias::value; }}
}}
namespace legacy {{ int moving() {{ return {call}; }} }}
int main() {{ return legacy::moving() != 13; }}
"
        );
        let sources = Sources::new(header, &source);
        let applied = source
            .replace("namespace legacy {", "namespace mason {")
            .replace("legacy::moving()", "mason::moving()");
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                assert_eq!(
                    answer(fe, &source, &["Style::value", "Class::value", "Alias::value"]),
                    [Ok(vec![]), Ok(vec![]), Ok(vec![])]
                );
            });
            clang(&sources, compat, &applied, None);
        }
    }
}

#[test]
fn a_using_declaration_in_the_moved_opening_still_imports_its_type() {
    let header = "namespace types { enum class Style { value = 7 }; }";
    let source = "#include \"lookup.h\"
namespace legacy {
  using ::types::Style;
  int moving() { return int(Style::value); }
}
int main() { return legacy::moving() != 7; }
";
    let sources = Sources::new(header, source);
    let applied = source
        .replace("namespace legacy {", "namespace mason {")
        .replace("legacy::moving()", "mason::moving()");
    for compat in ["19", "22"] {
        sources.check(compat, |fe| assert_eq!(answer(fe, source, &["Style::value"]), [Ok(vec![])]));
        clang(&sources, compat, &applied, None);
    }
}

#[test]
fn refuses_when_the_import_would_name_a_decoy_type() {
    let header = "namespace decoy { enum class Style { value = 29 }; }
namespace legacy { using namespace decoy; }
";
    let source = "#include \"lookup.h\"
namespace legacy { enum class Style { value = 7 }; }
namespace {
  using legacy::Style;
  int check() { return int(Style::value); }
}
int main() { return check() != 7; }
";
    let sources = Sources::new(header, source);
    let applied = source.replace("namespace legacy {", "namespace mason {");
    for compat in ["19", "22"] {
        sources.check(compat, |fe| assert!(answer(fe, source, &["Style::value"])[0].is_err()));
        clang(&sources, compat, source, None);
        // The changed program compiles but reads the decoy's enumerator.
        clang(&sources, compat, &applied.replace("check() != 7", "check() != 29"), None);
    }
}

#[test]
fn retained_enum_head_survives_a_nested_header_split() {
    let header = "namespace legacy {
namespace sys {
namespace path {
enum class Style { native, posix };
int moving(int s);
}
}
}
";
    let source = "#include \"lookup.h\"
namespace {
using legacy::sys::path::Style;
Style real(Style s) {
  if (s != Style::native) return s;
  return Style::posix;
}
}
namespace legacy::sys::path {
int moving(int s) { return real(Style::native) == Style::posix ? s : 0; }
}
int main() { return legacy::sys::path::moving(7) != 7; }
";
    let sources = Sources::new(header, source);
    std::fs::write(
        sources.0.join("split.h"),
        "namespace legacy::sys::path { enum class Style { native, posix }; }
namespace mason::sys::path { int moving(int s); }
",
    )
    .unwrap();
    let applied = source
        .replace("lookup.h", "split.h")
        .replace("namespace legacy::sys::path {", "namespace mason::sys::path {")
        .replace("legacy::sys::path::moving(7)", "mason::sys::path::moving(7)");
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let kept_header = opening(fe, "lookup.h", "legacy");
            let moved_source = opening(fe, "main.cpp", "legacy");
            let inner = opening(fe, "lookup.h", "path");
            let pos = ast.namespace_def(inner).unwrap().namespace_kw;
            let (file, _) = fe.sm.offset_of(pos).unwrap();
            let offset = u32::try_from(header.find("int moving").unwrap()).unwrap();
            let cut = fe.sm.loc(file, offset);
            let mut segments = Vec::new();
            for opening in [kept_header, opening(fe, "lookup.h", "sys"), inner] {
                segments.push(OpeningWrapSegment {
                    opening,
                    start: None,
                    end: Some(cut),
                    side: SplitSide::Retained,
                });
                segments.push(OpeningWrapSegment {
                    opening,
                    start: Some(cut),
                    end: None,
                    side: SplitSide::Moved,
                });
            }
            segments.push(OpeningWrapSegment {
                opening: moved_source,
                start: None,
                end: None,
                side: SplitSide::Moved,
            });
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[kept_header, moved_source],
                &segments,
                ast.symbols().intern("mason"),
                &[],
            )
            .unwrap();
            assert_eq!(
                answers(fe, &session, source, &["Style::native", "Style::posix"]),
                [Ok(vec![]), Ok(vec![])]
            );
        });
        clang(&sources, compat, &applied, None);
    }
}
