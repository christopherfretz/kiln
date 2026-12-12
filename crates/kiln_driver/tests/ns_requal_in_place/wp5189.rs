//! WP-5189: a block-scope directive's written nomination follows its
//! out-of-line definition's projected owner ([namespace.memdef], [namespace.udir]).

use kiln_driver::{
    MemberDeclaratorForm, OpeningWrapSegment, SplitSide, respell_admissible,
    respell_admissible_projected, respell_member_declarator_admissible,
};
use kiln_source::symbol::Symbol;

use super::member::clang;
use super::*;

const BODY_DIRECTIVE: &str = r#"namespace legacy {
struct Text { int size; };
namespace sys::fs {
enum Mode { Create = 2 };
enum Flag { None = 3 };
inline int open(Text text, Mode mode, Flag flag) {
    return text.size + int(mode) + int(flag);
}
}
struct Writer { static int write(Text); };
}
int legacy::Writer::write(Text text) {
    BODY
}
int main() { return legacy::Writer::write({4}) - 9; }
"#;

fn nominee(fe: &FrontEnd<'_, '_>) -> WrittenRefId {
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| {
            (r.role == RefRole::UsingDirective && fe.sm.offset_of(r.range.lo).is_some())
                .then_some(id)
        })
        .expect("missing written using-directive")
}

fn moved_opening<'a>(fe: &'a FrontEnd<'_, '_>, op: DeclId) -> RequalSession<'a, 'static> {
    RequalSession::with_split_segments(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[op],
        &[OpeningWrapSegment { opening: op, start: None, end: None, side: SplitSide::Moved }],
        fe.ast.symbols().intern("acme"),
        &[],
    )
    .unwrap()
}

fn as_written(
    session: &RequalSession<'_, '_>,
    fe: &FrontEnd<'_, '_>,
) -> Result<Vec<Symbol>, RequalReason> {
    respell_admissible(session, nominee(fe), 0, NsRef::Real(fe.ast.tu), false)
}

#[test]
fn moved_out_of_line_body_keeps_its_directive() {
    let statement = "using namespace sys::fs; return open(text, Create, None);";
    for body in [
        statement.to_owned(),
        format!("{{ {statement} }}"),
        format!("return [text] {{ {statement} }}();"),
    ] {
        let source = BODY_DIRECTIVE.replace("BODY", &body);
        let edited = source
            .replace("namespace legacy", "namespace acme")
            .replace("legacy::Writer", "acme::Writer");
        for compat in ["19", "22"] {
            let sources = Sources::new("", &source);
            sources.check(compat, |fe| {
                let op = opening(fe, "main.cpp", "legacy");
                let session = moved_opening(fe, op);
                assert_eq!(as_written(&session, fe), Ok(vec![]), "{body}");
                let site = row(fe, &source, "Writer::write(Text text)");
                let edit = respell_member_declarator_admissible(
                    &session,
                    site,
                    1,
                    NsRef::New(0),
                    MemberDeclaratorForm::Unrooted,
                )
                .unwrap();
                let acme = fe.ast.symbols().intern("acme");
                assert_eq!(edit.namespace_prefix, [acme]);
                let offset = u32::try_from(source.rfind("legacy::Writer::write").unwrap()).unwrap();
                let at = fe.sm.loc(fe.main_file.unwrap(), offset);
                let main_call = fe
                    .ast
                    .written_refs
                    .iter()
                    .find_map(|(id, r)| (r.role == RefRole::Nns && r.range.lo == at).then_some(id))
                    .expect("missing qualifier of the call from main");
                assert_eq!(
                    respell_admissible(&session, main_call, 1, NsRef::New(0), false),
                    Ok(vec![acme])
                );
            });
            clang(&sources, compat, &edited, None);
        }
    }
}

#[test]
fn a_retained_body_keeps_its_original_nominee() {
    let source = BODY_DIRECTIVE
        .replace("BODY", "using namespace sys::fs; return open(text, Create, None);")
        + "\nnamespace legacy { int marker; }\n";
    let edited =
        source.replace("namespace legacy { int marker; }", "namespace acme { int marker; }");
    for compat in ["19", "22"] {
        let sources = Sources::new("", &source);
        sources.check(compat, |fe| {
            // The other opening moves, while the body and its nominee stay.
            let op = fe.ast.namespace_defs().last().unwrap().decl;
            let session = moved_opening(fe, op);
            assert_eq!(as_written(&session, fe), Ok(vec![]));
        });
        clang(&sources, compat, &edited, None);
    }
}

#[test]
fn a_moved_body_refuses_a_different_nominee() {
    let source = r#"namespace sys::fs { constexpr int marker = 17; }
namespace legacy { namespace sys::fs { constexpr int marker = 7; } }
namespace legacy { struct Worker { static int work(); }; }
int legacy::Worker::work() { using namespace sys::fs; return marker; }
int main() { return legacy::Worker::work() - EXPECTED; }
"#;
    let input = source.replace("EXPECTED", "7");
    let edited = source
        .replace("namespace legacy { struct Worker", "namespace acme { struct Worker")
        .replace("legacy::Worker", "acme::Worker");
    for compat in ["19", "22"] {
        let sources = Sources::new("", &input);
        sources.check(compat, |fe| {
            let op = fe.ast.namespace_defs().last().unwrap().decl;
            let session = moved_opening(fe, op);
            assert_eq!(as_written(&session, fe), Err(RequalReason::QualifierUnstable));
        });
        clang(&sources, compat, &input, None);
        clang(&sources, compat, &edited.replace("EXPECTED", "17"), None);
        let corrected =
            edited.replace("using namespace sys::fs;", "using namespace ::legacy::sys::fs;");
        clang(&sources, compat, &corrected.replace("EXPECTED", "7"), None);
    }
}

#[test]
fn a_local_name_can_shadow_a_replacement_nomination() {
    let source = "namespace decoy {}\n".to_owned()
        + &BODY_DIRECTIVE.replace(
            "BODY",
            "namespace acme = decoy; using namespace sys::fs; return open(text, Create, None);",
        );
    let edited = source
        .replace("namespace legacy", "namespace acme")
        .replace("legacy::Writer", "acme::Writer");
    for compat in ["19", "22"] {
        let sources = Sources::new("", &source);
        sources.check(compat, |fe| {
            let session = moved_opening(fe, opening(fe, "main.cpp", "legacy"));
            let directive = nominee(fe);
            assert_eq!(as_written(&session, fe), Ok(vec![]));
            assert_eq!(
                respell_admissible_projected(&session, directive, 2, false),
                Err(RequalReason::NoEvidence),
            );
            let symbols = fe.ast.symbols();
            assert_eq!(
                respell_admissible_projected(&session, directive, 2, true),
                Ok(["acme", "sys", "fs"].map(|name| symbols.intern(name)).to_vec()),
            );
        });
        let rooted = edited.replace("using namespace sys::fs;", "using namespace ::acme::sys::fs;");
        let unrooted = rooted.replace("::acme::sys::fs", "acme::sys::fs");
        clang(&sources, compat, &rooted, None);
        clang(&sources, compat, &unrooted, Some("in namespace 'decoy'"));
    }
}
