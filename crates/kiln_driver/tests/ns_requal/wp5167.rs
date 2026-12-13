//! A leading `::` can start a C-style cast's operand ([expr.cast]).
//! The same edit after `decltype(expr)` can change the declarator grammar
//! ([dcl.type.decltype], [dcl.meaning]).

use std::process::Command;

use kiln_driver::{OpeningWrapSegment, SplitSide};

use super::*;

const ENDIAN: &str = "\
namespace legacy {
enum class endianness { big, little };
namespace support { namespace endian {
template<class V, endianness E> V read(const void *p) { return *(const V*)p; }
inline int other() { return 0; }
}}
}
";
const READER: &str = "\
#include \"endian.h\"
namespace legacy {
constexpr int moved() { return 9; }
namespace msgpack {
constexpr endianness Endianness = endianness::big;
struct Reader { const char *Current; int read(); };
}
}
";
const MAIN: &str = "\
#include \"reader.h\"
using namespace legacy;
using namespace legacy::support;
using namespace msgpack;
int Reader::read() {
  return endian::other() + (int)endian::read<char, Endianness>(Current);
}
int main() { return Reader{\"*\"}.read() - 42; }
";

#[test]
fn rooted_cast_operand_after_header_split() {
    let scratch = Scratch::new();
    scratch.write("endian.h", ENDIAN);
    scratch.write("reader.h", READER);
    let path = scratch.write("reader.cpp", MAIN);
    for compat in [19, 22] {
        let prefix = parse_at_compat(&path, MAIN, compat, |fe, _, _| {
            let ast = fe.ast;
            let legacy = ns(ast, &["legacy"]);
            let opening = ast
                .namespace_defs()
                .find(|n| {
                    ast.first(n.decl) == legacy
                        && fe.sm.offset_of(n.namespace_kw).is_some_and(|(file, _)| {
                            Path::new(fe.sm.file_name(file)).ends_with("reader.h")
                        })
                })
                .unwrap();
            let same_file_start = opening.namespace_kw;
            let namespace_offset = READER.find("namespace legacy").unwrap();
            let cut_offset = READER.find("namespace msgpack").unwrap();
            let cut =
                same_file_start.with_offset(u32::try_from(cut_offset - namespace_offset).unwrap());
            let segments = [
                OpeningWrapSegment {
                    opening: opening.decl,
                    start: None,
                    end: Some(cut),
                    side: SplitSide::Moved,
                },
                OpeningWrapSegment {
                    opening: opening.decl,
                    start: Some(cut),
                    end: None,
                    side: SplitSide::Retained,
                },
            ];
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[opening.decl],
                &segments,
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let read =
                row(fe, MAIN.find("endian::read").unwrap() + "endian::".len(), RefRole::Expr);
            let target = NsRef::Real(ns(ast, &["legacy", "support", "endian"]));
            let path = respell_admissible(&session, read, 1, target, true).unwrap();
            spell(ast, &path, true)
        });
        assert_eq!(prefix, "::legacy::support::endian::");
        let applied = Scratch::new();
        applied.write("endian.h", ENDIAN);
        applied.write(
            "reader.h",
            &READER
                .replace("namespace legacy", "namespace acme")
                .replace("namespace msgpack", "}\nnamespace legacy {\nnamespace msgpack"),
        );
        let main = MAIN.replace("(int)endian::read", &format!("(int){prefix}read"));
        let path =
            applied.write("reader.cpp", &format!("{main}\nstatic_assert(acme::moved() == 9);\n"));
        clang(&path, compat, true);
    }
}

#[test]
fn cast_proof_is_at_the_operand_boundary() {
    let src = "\
namespace n {
constexpr int value = 5;
using Number = long;
constexpr long f() { return (Number) /* cast operand */ value; }
}
int main() { return n::f() - 5; }
";
    let scratch = Scratch::new();
    let path = scratch.write("cast.cpp", src);
    for compat in [19, 22] {
        let prefix = parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let target = NsRef::Real(ns(ast, &["n"]));
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let operand_at = src.rfind("value").unwrap();
            let value = row(fe, operand_at, RefRole::Expr);
            let (cast, close) = ast.exprs.c_style_cast_type_closes().next().unwrap();
            assert_eq!(fe.sm.offset_of(close).unwrap().1 as usize, src.find(") /*").unwrap());
            assert_eq!(fe.sm.offset_of(ast.end_loc(cast)).unwrap().1 as usize, operand_at);
            let prefix = requal_admissible(&session, value, target, true).unwrap();
            spell(ast, &prefix, true)
        });
        assert_eq!(prefix, "::n::");
        let src = src.replace("*/ value", &format!("*/ {prefix}value"));
        clang(&scratch.write("rooted-cast.cpp", &src), compat, true);
    }
}

#[test]
fn if_condition_closes_admit_and_decltype_refuses() {
    let src = "\
namespace n { struct Result {}; Result make(); void hit() {} int number() { return 0; } }
decltype(n::Result{}) n::make() { return {}; }
#define CAST(T) (T)
int main() {
  if (sizeof(int)) n::hit();
  if (alignof(int)) n::hit();
  if (noexcept(n::hit())) n::hit();
  if ((true)) n::hit();
  if ((int)0) n::hit();
  if (int(1)) n::hit();
  if (static_cast<int>(1)) n::hit();
  return CAST(int)n::number();
}
";
    let scratch = Scratch::new();
    let path = scratch.write("other-parens.cpp", src);
    for compat in [19, 22] {
        parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let target = NsRef::Real(ns(ast, &["n"]));
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let decl = row(fe, src.find("n::make").unwrap() + "n::".len(), RefRole::Redecl);
            assert_eq!(
                respell_admissible(&session, decl, 1, target, true),
                Err(RequalReason::QualifierGlues)
            );
            // WP-5204: the `)` before `n::hit()` closes each `if` condition,
            // so adding leading `::` certifies and compiles cleanly.
            for (at, _) in src.match_indices(") n::hit()") {
                let call = row(fe, at + ") n::".len(), RefRole::Expr);
                let path = respell_admissible(&session, call, 1, target, true)
                    .unwrap_or_else(|r| panic!("c{compat}, call at {at}: {r:?}"));
                assert_eq!(spell(ast, &path, true), "::n::", "c{compat}, call at {at}");
            }
            let cast = row(fe, src.rfind("n::number").unwrap() + "n::".len(), RefRole::Expr);
            assert_eq!(
                respell_admissible(&session, cast, 1, target, true),
                Err(RequalReason::QualifierGlues)
            );
        });
        clang(&path, compat, true);
        let ok_if = src.replace(") n::hit()", ") ::n::hit()");
        clang(&scratch.write("rooted-if.cpp", &ok_if), compat, true);
        let bad = src.replace("}) n::make", "}) ::n::make");
        clang(&scratch.write("glued-decltype.cpp", &bad), compat, false);
    }
}

fn clang(path: &Path, compat: u8, accept: bool) {
    let exe = path.with_extension("run");
    let compiler = format!("clang++-{compat}");
    let result =
        Command::new(&compiler).args(["-std=c++20"]).arg(path).arg("-o").arg(&exe).output();
    let result = match result {
        Ok(result) => result,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => panic!("{compiler}: {e}"),
    };
    assert_eq!(
        result.status.success(),
        accept,
        "{compiler} {}: {}",
        path.display(),
        String::from_utf8_lossy(&result.stderr)
    );
    if accept {
        assert!(Command::new(exe).status().unwrap().success());
    }
}
