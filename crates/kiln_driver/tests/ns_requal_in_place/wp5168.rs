//! WP-5168 (rule Q): in a split session a declaration written outside its
//! semantic namespace follows its entity. Each case lists one line per
//! written name of main.cpp:
//!
//! `role text@offset | as written | projected | projected, rooted | forms`
//!
//! The projected columns replace the namespace components of the row's
//! qualifier by the projected owner (of the row's entity, or of the class
//! for a member declarator). The forms column holds the unrooted,
//! parenthesized rooted and trailing-return declarator forms.

use kiln_ast::decl::DeclKind;
use kiln_ast::ns_lookup::NsRef;
use kiln_ast::written_refs::QualLink;
use kiln_driver::{
    MemberDeclaratorForm, OpeningWrapSegment, RequalSession, SplitSide, respell_admissible,
    respell_member_declarator_admissible, respell_namespace_declarator_admissible,
};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use super::*;

/// A plan: a top-level `legacy` opening is cut at each `/*M*/` (Moved
/// starts) and `/*R*/` (Retained starts) marker and starts Retained; an
/// opening that holds `/*ALL*/` moves whole. Other openings are not edited.
fn plan(
    fe: &FrontEnd<'_, '_>,
    header: &str,
    source: &str,
) -> (Vec<DeclId>, Vec<OpeningWrapSegment>) {
    let mut edited = Vec::new();
    let mut segments = Vec::new();
    for (file, text) in [("lookup.h", header), ("main.cpp", source)] {
        for def in fe.ast.namespace_defs() {
            let Some((fid, lo)) = fe.sm.offset_of(def.namespace_kw) else { continue };
            if Path::new(fe.sm.file_name(fid)).file_name().is_none_or(|f| f != file) {
                continue;
            }
            if fe.ast.decls.lexical_ctx(def.decl) != Some(fe.ast.tu) {
                continue;
            }
            let name = fe.ast.decls.get(def.decl).name().as_ident();
            if name.is_none_or(|s| fe.ast.symbols().as_str(s) != "legacy") {
                continue;
            }
            let Some(rbrace) = def.rbrace else { continue };
            let hi = fe.sm.offset_of(rbrace).unwrap().1;
            let body = &text[lo as usize..hi as usize];
            let mut cuts: Vec<(u32, SplitSide)> = Vec::new();
            for (marker, side) in [("/*M*/\n", SplitSide::Moved), ("/*R*/\n", SplitSide::Retained)]
            {
                let mut from = 0;
                while let Some(i) = body[from..].find(marker) {
                    let at = from + i + marker.len();
                    let skip = body[at..].len() - body[at..].trim_start().len();
                    cuts.push((lo + u32::try_from(at + skip).unwrap(), side));
                    from = at;
                }
            }
            cuts.sort_by_key(|c| c.0);
            let whole = body.contains("/*ALL*/");
            if cuts.is_empty() && !whole {
                continue;
            }
            edited.push(def.decl);
            let mut start: Option<Loc> = None;
            let mut side = if whole { SplitSide::Moved } else { SplitSide::Retained };
            for (offset, next) in cuts {
                let at = Loc::from_raw(def.namespace_kw.to_raw() + (offset - lo));
                segments.push(OpeningWrapSegment { opening: def.decl, start, end: Some(at), side });
                start = Some(at);
                side = next;
            }
            segments.push(OpeningWrapSegment { opening: def.decl, start, end: None, side });
        }
    }
    (edited, segments)
}

fn text(fe: &FrontEnd<'_, '_>, lo: Loc, hi: Loc) -> String {
    let (Some((f1, a)), Some((f2, b))) = (fe.sm.offset_of(lo), fe.sm.offset_of(hi)) else {
        return "<macro>".to_owned();
    };
    if f1 != f2 || b < a {
        return "<?>".to_owned();
    }
    fe.sm.text(f1)[a as usize..b as usize].to_owned()
}

fn path(fe: &FrontEnd<'_, '_>, r: Result<Vec<Symbol>, RequalReason>) -> String {
    match r {
        Ok(p) => {
            p.iter().map(|s| fe.ast.symbols().as_str(*s).to_owned()).collect::<Vec<_>>().join("::")
        }
        Err(e) => format!("{e:?}"),
    }
}

fn lines(fe: &FrontEnd<'_, '_>, header: &str, source: &str) -> Vec<String> {
    let ast = fe.ast;
    let refs = &ast.written_refs;
    let (edited, segments) = plan(fe, header, source);
    let acme = ast.symbols().intern("acme");
    let session = RequalSession::with_split_segments(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &edited,
        &segments,
        acme,
        &[],
    )
    .unwrap();
    let main = fe.main_file.unwrap();
    let mut out = Vec::new();
    for (id, r) in refs.iter() {
        let Some((fid, off)) = fe.sm.offset_of(r.range.lo) else { continue };
        if fid != main {
            continue;
        }
        let mut chain = Vec::new();
        let mut q = r.qualifier.link();
        while let QualLink::Entry(prev) = q {
            chain.push(prev);
            q = refs.get(prev).qualifier.link();
        }
        chain.reverse();
        let namespaces = chain
            .iter()
            .take_while(|&&c| {
                refs.get(c).entity.is_some_and(|e| {
                    matches!(
                        ast.decls.get(e).kind(),
                        DeclKind::Namespace | DeclKind::NamespaceAlias
                    )
                })
            })
            .count();
        let member = namespaces < chain.len() && r.role == RefRole::Redecl;
        let replaced = u8::try_from(namespaces).unwrap();
        let owner = session.projected_ref_owner(if member { chain[namespaces] } else { id });
        let written = respell_admissible(&session, id, 0, NsRef::Real(ast.tu), false);
        let respell = |rooted| match owner {
            Ok(target) => path(fe, respell_admissible(&session, id, replaced, target, rooted)),
            Err(e) => format!("{e:?}"),
        };
        let written = written.map_or_else(|e| format!("{e:?}"), |_| "ok".to_owned());
        let mut line = format!(
            "{:?} {}@{off} | {written} | {} | {}",
            r.role,
            text(fe, r.range.lo, r.range.hi),
            respell(false),
            respell(true),
        );
        if matches!(r.role, RefRole::Redecl | RefRole::SpecTarget)
            && !chain.is_empty()
            && let Ok(target) = owner
        {
            let forms = [
                MemberDeclaratorForm::Unrooted,
                MemberDeclaratorForm::ParenthesizedRooted,
                MemberDeclaratorForm::TrailingReturn,
            ]
            .map(|form| {
                let edit = if member {
                    respell_member_declarator_admissible(&session, id, replaced, target, form)
                } else {
                    respell_namespace_declarator_admissible(&session, id, replaced, target, form)
                };
                path(fe, edit.map(|e| e.namespace_prefix))
            });
            line.push_str(" | ");
            line.push_str(&forms.join(" "));
        }
        out.push(line);
    }
    out
}

/// Every expected line is an answer of the session, for both baselines.
fn check(header: &str, source: &str, expected: &[&str]) {
    for compat in ["19", "22"] {
        Sources::new(header, source).check(compat, |fe| {
            let got = lines(fe, header, source);
            for want in expected {
                assert!(
                    got.iter().any(|line| line == want),
                    "c{compat}: missing `{want}` in\n{}",
                    got.join("\n")
                );
            }
        });
    }
}

#[test]
fn the_example() {
    let header = "namespace legacy {\nstruct PassRegistry {};\nvoid initializeDomPass(PassRegistry &);\n/*M*/\nint moving();\n}\n";
    let source = "#include \"lookup.h\"\n\
void legacy::initializeDomPass(PassRegistry &) {}\n\
int legacy::moving() { return 0; }\n\
int main(){ legacy::PassRegistry r; legacy::initializeDomPass(r); return legacy::moving(); }\n";
    check(
        header,
        source,
        &[
            "Type PassRegistry@51 | ok | legacy | legacy",
            "Redecl initializeDomPass@33 | ok | legacy | legacy | legacy legacy legacy",
            "Redecl moving@82 | QualifierUnstable | acme | acme | acme acme acme",
            "Expr initializeDomPass@149 | ok | legacy | legacy",
            "Expr moving@186 | QualifierUnstable | acme | acme",
        ],
    );
}

#[test]
fn names_of_a_function() {
    let header = "namespace legacy {\nstruct Keep {};\nint keep();\n/*M*/\nstruct Mv {};\nint moving(Keep &, Mv &, int = 0);\nint helper();\n}\n";
    let source = "#include \"lookup.h\"\n\
int legacy::moving(Keep &k, Mv &m, int d) { Keep k2; Mv m2; return keep() + helper() + d; }\n\
auto legacy::helper() -> int { return sizeof(Keep) + sizeof(Mv); }\n";
    check(
        header,
        source,
        &[
            "Type Keep@39 | QualifierUnstable | legacy | legacy",
            "Type Mv@48 | ok | acme | acme",
            "Type Keep@64 | QualifierUnstable | legacy | legacy",
            "Type Mv@73 | ok | acme | acme",
            "Expr keep@87 | QualifierUnstable | legacy | legacy",
            "Expr helper@96 | ok | acme | acme",
            "Redecl moving@32 | QualifierUnstable | acme | acme | acme acme acme",
            "Type Keep@157 | QualifierUnstable | legacy | legacy",
            "Type Mv@172 | ok | acme | acme",
            "Redecl helper@125 | QualifierUnstable | acme | acme | acme acme TrailingReturnForm",
        ],
    );
}

#[test]
fn variable() {
    let header = "namespace legacy {\nint keep();\n/*M*/\nextern int v;\nint mv();\n}\n";
    let source = "#include \"lookup.h\"\n\
int legacy::v = keep() + mv();\n";
    check(
        header,
        source,
        &[
            "Redecl v@32 | QualifierUnstable | acme | acme | acme acme TrailingReturnForm",
            "Expr keep@36 | QualifierUnstable | legacy | legacy",
            "Expr mv@45 | ok | acme | acme",
        ],
    );
}

#[test]
fn members_of_a_moving_class() {
    let header = "namespace legacy {\nstruct Keep { void km(); static int kk; };\n/*M*/\nstruct S { void m(Keep); static int k; struct In; In *f(); };\n}\n";
    let source = "#include \"lookup.h\"\n\
void legacy::S::m(Keep) { Keep x; (void)x; }\n\
int legacy::S::k = sizeof(Keep);\n\
struct legacy::S::In { Keep k; };\n\
legacy::S::In *legacy::S::f() { return nullptr; }\n\
void legacy::Keep::km() { S s; (void)s; }\n\
int legacy::Keep::kk = sizeof(S);\n";
    check(
        header,
        source,
        &[
            "Nns S@33 | QualifierUnstable | acme | acme",
            "Type Keep@38 | QualifierUnstable | legacy | legacy",
            "Redecl m@36 | QualifierUnstable | acme | acme | acme acme acme",
            "Redecl k@80 | QualifierUnstable | acme | acme | acme acme TrailingReturnForm",
            "Type Keep@91 | QualifierUnstable | legacy | legacy",
            "Redecl In@116 | QualifierUnstable | acme | GccPortability | DeclaratorId DeclaratorId DeclaratorId",
            "Type Keep@121 | QualifierUnstable | legacy | legacy",
            "Nns S@140 | QualifierUnstable | acme | acme",
            "Redecl f@158 | QualifierUnstable | acme | acme | acme UnsupportedForm UnsupportedForm",
            "Type S@208 | QualifierUnstable | acme | acme",
            "Redecl km@201 | ok | legacy | legacy | legacy legacy legacy",
            "Redecl kk@242 | ok | legacy | legacy | legacy legacy TrailingReturnForm",
        ],
    );
}

#[test]
fn tag_definitions() {
    let header = "namespace legacy {\nstruct Keep {};\nstruct KFwd;\n/*M*/\nstruct Fwd;\nenum class E : int;\n}\n";
    let source = "#include \"lookup.h\"\n\
struct legacy::Fwd { Keep k; };\n\
enum class legacy::E : int { a = sizeof(Keep) };\n\
struct legacy::KFwd { Fwd *f; };\n";
    check(
        header,
        source,
        &[
            "Redecl Fwd@35 | QualifierUnstable | acme | GccPortability | UnsupportedForm UnsupportedForm UnsupportedForm",
            "Type Keep@41 | QualifierUnstable | legacy | legacy",
            "Redecl E@71 | QualifierUnstable | acme | GccPortability | UnsupportedForm UnsupportedForm UnsupportedForm",
            "Type Keep@92 | QualifierUnstable | legacy | legacy",
            "Redecl KFwd@116 | ok | legacy | GccPortability | UnsupportedForm UnsupportedForm UnsupportedForm",
            "Type Fwd@123 | QualifierUnstable | acme | acme",
        ],
    );
}

#[test]
fn templates() {
    let header = "namespace legacy {\nstruct Keep {};\ntemplate<class T> struct KT { void m(); };\n/*M*/\ntemplate<class T> struct Tm { void m(); static int k; };\ntemplate<class T> int ft(T);\ntemplate<class T> extern int vt;\n}\n";
    let source = "#include \"lookup.h\"\n\
template<class T> void legacy::Tm<T>::m() { Keep k; (void)k; }\n\
template<class T> int legacy::Tm<T>::k = sizeof(Keep);\n\
template<> struct legacy::Tm<int> { Keep k; };\n\
template struct legacy::Tm<char>;\n\
template<class T> int legacy::ft(T) { return sizeof(Keep); }\n\
template<> int legacy::ft<int>(int) { return sizeof(Keep); }\n\
template int legacy::ft<long>(long);\n\
template<class T> int legacy::vt = sizeof(Keep);\n\
template<class T> void legacy::KT<T>::m() { Tm<T> t; (void)t; }\n\
template<> struct legacy::KT<int> { Tm<int> t; };\n";
    check(
        header,
        source,
        &[
            "Nns Tm@51 | QualifierUnstable | acme | acme",
            "Type Keep@64 | QualifierUnstable | legacy | legacy",
            "Redecl m@58 | QualifierUnstable | acme | acme | acme acme acme",
            "Redecl k@120 | QualifierUnstable | acme | acme | acme acme TrailingReturnForm",
            "SpecTarget Tm@164 | QualifierUnstable | acme | GccPortability | DeclarativeRow DeclarativeRow DeclarativeRow",
            "Type Keep@174 | QualifierUnstable | legacy | legacy",
            "SpecTarget Tm@209 | QualifierUnstable | acme | acme | DeclarativeRow DeclarativeRow DeclarativeRow",
            "Redecl ft@249 | QualifierUnstable | acme | acme | acme acme acme",
            "SpecTarget ft@303 | QualifierUnstable | acme | acme | DeclarativeRow DeclarativeRow DeclarativeRow",
            "SpecTarget ft@362 | QualifierUnstable | acme | acme | DeclarativeRow DeclarativeRow DeclarativeRow",
            "Redecl vt@408 | QualifierUnstable | acme | acme | acme acme TrailingReturnForm",
            "Type Keep@420 | QualifierUnstable | legacy | legacy",
            "Redecl m@465 | ok | legacy | legacy | legacy legacy legacy",
            "SpecTarget KT@517 | ok | legacy | GccPortability | DeclarativeRow DeclarativeRow DeclarativeRow",
        ],
    );
}

#[test]
fn qualified_friends() {
    let header = "namespace legacy {\nstruct Keep {};\nint keep(Keep);\n/*M*/\nint moving(Keep);\nstruct S;\ntemplate<class T> int ft(T);\n}\n";
    let source = "#include \"lookup.h\"\n\
struct G { friend int legacy::moving(legacy::Keep); friend int legacy::keep(legacy::Keep); friend struct legacy::S; friend int legacy::ft<>(int); };\n";
    check(
        header,
        source,
        &[
            "Elaborated moving@50 | QualifierUnstable | acme | acme",
            "Elaborated keep@91 | ok | legacy | legacy",
            "Elaborated S@133 | QualifierUnstable | acme | acme",
            "Elaborated ft@155 | QualifierUnstable | acme | acme",
        ],
    );
}

#[test]
fn redeclared_in_an_opening_nested_and_alias() {
    let header = "namespace legacy {\nstruct Keep {};\n/*M*/\nint moving(Keep);\nnamespace sub { int deep(Keep); }\n}\n";
    let source = "#include \"lookup.h\"\n\
namespace legacy {\n/*ALL*/\nint moving(Keep);\n}\n\
namespace L = legacy;\n\
int legacy::moving(Keep) { return 0; }\n\
int legacy::sub::deep(Keep) { return 0; }\n\
int L::moving(legacy::Keep);\n";
    check(
        header,
        source,
        &[
            "Redecl moving@101 | QualifierUnstable | acme | acme | acme acme acme",
            "Type Keep@108 | QualifierUnstable | legacy | legacy",
            "Redecl deep@145 | QualifierUnstable | acme::sub | acme::sub | acme::sub acme::sub acme::sub",
            "Type Keep@150 | QualifierUnstable | legacy | legacy",
            "Redecl moving@177 | QualifierUnstable | acme | acme | acme UnsupportedForm UnsupportedForm",
        ],
    );
}

#[test]
fn names_through_a_using_directive() {
    let header = "namespace legacy {\nstruct Keep { int x; };\nint keep();\n/*M*/\nint moving(Keep);\nint mv();\n}\n";
    let source = "#include \"lookup.h\"\n\
using namespace legacy;\n\
int legacy::moving(Keep k) { return keep() + mv() + k.x; }\n";
    check(
        header,
        source,
        &[
            "Type Keep@63 | ok | legacy | legacy",
            "Expr keep@80 | ok | legacy | legacy",
            "Expr mv@89 | ok | acme | acme",
            "Redecl moving@56 | QualifierUnstable | acme | acme | acme acme acme",
        ],
    );
}

#[test]
fn declared_only_by_friends_moving() {
    let header = "namespace legacy {\nstruct Keep {};\n/*M*/\nstruct A { friend int f(A); friend int g(A, Keep); };\n}\n";
    let source = "#include \"lookup.h\"\n\
int legacy::f(A) { return 1; }\n\
int legacy::g(A, Keep) { return 2; }\n";
    check(
        header,
        source,
        &[
            "Type A@34 | ok | acme | acme",
            "Type Keep@68 | QualifierUnstable | legacy | legacy",
            "Redecl f@32 | NoEvidence | NoEvidence | NoEvidence | NoEvidence NoEvidence NoEvidence",
        ],
    );
}

#[test]
fn owning_declarations_on_both_sides() {
    let header = "namespace legacy {\nstruct Keep {};\nint both(Keep);\n/*M*/\nint both(Keep);\nint mv();\n}\n";
    let source = "#include \"lookup.h\"\n\
int legacy::both(Keep) { return mv(); }\n";
    check(
        header,
        source,
        &[
            "Redecl both@32 | QualifierUnstable | QualifierUnstable | QualifierUnstable",
            "Type Keep@37 | NoEvidence | NoEvidence | NoEvidence",
            "Expr mv@52 | NoEvidence | NoEvidence | NoEvidence",
        ],
    );
}

#[test]
fn definition_inside_the_retained_part() {
    let header = "namespace legacy {\nstruct Keep {};\n/*M*/\nnamespace sub { int deep(); }\nint moving();\n}\n";
    let source = "#include \"lookup.h\"\n\
namespace legacy {\nint sub::deep() { return 0; }\n}\n";
    check(
        header,
        source,
        &[
            "Redecl deep@48 | QualifierUnstable | QualifierUnstable | QualifierUnstable | QualifierUnstable QualifierUnstable QualifierUnstable",
        ],
    );
}

#[test]
fn names_in_a_friend_declarator() {
    let header = "namespace legacy {\nstruct Keep {};\n/*M*/\nint moving(Keep);\nstruct Mv {};\nint m2(Mv);\n}\n";
    let source = "#include \"lookup.h\"\n\
struct G { friend int legacy::moving(Keep); friend int legacy::m2(Mv); };\n";
    check(
        header,
        source,
        &[
            "Elaborated moving@50 | QualifierUnstable | acme | acme",
            "Type Keep@57 | NoEvidence | NoEvidence | NoEvidence",
            "Elaborated m2@83 | QualifierUnstable | acme | acme",
        ],
    );
}

#[test]
fn lambda_and_local_class() {
    let header = "namespace legacy {\nstruct Keep { int x; };\nint keep();\n/*M*/\nextern int v;\nint mv();\nint moving();\n}\n";
    let source = "#include \"lookup.h\"\n\
int legacy::v = [] { Keep k{3}; return keep() + mv() + k.x; }();\n\
int legacy::moving() { struct L { int f() { return mv() + keep(); } }; return L().f(); }\n";
    // A local class follows its function. The rows of a lambda in the
    // initializer of a followed variable refuse (the walk to the variable
    // through the closure owner is a step of the design).
    check(
        header,
        source,
        &[
            "Redecl v@32 | QualifierUnstable | acme | acme | acme acme TrailingReturnForm",
            "Type Keep@41 | NoEvidence | NoEvidence | NoEvidence",
            "Expr mv@68 | NoEvidence | NoEvidence | NoEvidence",
            "Expr mv@136 | ok | acme | acme",
            "Expr keep@143 | QualifierUnstable | legacy | legacy",
            "Redecl moving@97 | QualifierUnstable | acme | acme | acme acme acme",
        ],
    );
}

#[test]
fn block_scope_extern() {
    let header = "namespace legacy {\nint le();\n/*M*/\nint user();\nint both();\nint lm();\n}\n";
    let source = "#include \"lookup.h\"\n\
int legacy::user() { extern int le(); return le(); }\n\
int legacy::both() { extern int lm(); return lm(); }\n";
    check(
        header,
        source,
        &[
            "Redecl user@32 | QualifierUnstable | acme | acme | acme acme acme",
            "Expr le@65 | NoEvidence | QualifierUnstable | QualifierUnstable",
            "Redecl both@85 | QualifierUnstable | acme | acme | acme acme acme",
            "Expr lm@118 | NoEvidence | QualifierUnstable | QualifierUnstable",
        ],
    );
}

#[test]
fn declared_only_by_friends_staying() {
    let header = "namespace legacy {\nstruct Keep {};\nstruct A { friend int f(A); };\n/*M*/\nint mv();\n}\n";
    let source = "#include \"lookup.h\"\n\
int legacy::f(A) { return mv(); }\n";
    check(
        header,
        source,
        &["Type A@34 | ok | legacy | legacy", "Expr mv@46 | QualifierUnstable | acme | acme"],
    );
}

#[test]
fn positions_after_the_declarator_id() {
    let header = "namespace legacy {\nstruct Keep { int x; };\nint keep();\n/*M*/\nint moving(Keep *, int (*)[sizeof(Keep)], int) noexcept(sizeof(Keep) > 0);\nint m3(Keep);\nauto m4() -> Keep;\nextern int arr[sizeof(Keep)];\nKeep m5();\n}\n";
    let source = "#include \"lookup.h\"\n\
int legacy::moving(Keep *p, int (*q)[sizeof(Keep)], int d = keep()) noexcept(sizeof(Keep) > 0) { return d; }\n\
int legacy::m3(Keep k = Keep());\n\
auto legacy::m4() -> Keep { return {}; }\n\
int legacy::arr[sizeof(Keep)];\n\
legacy::Keep legacy::m5() { return {}; }\n";
    check(
        header,
        source,
        &[
            "Type Keep@39 | QualifierUnstable | legacy | legacy",
            "Type Keep@64 | QualifierUnstable | legacy | legacy",
            "Expr keep@80 | QualifierUnstable | legacy | legacy",
            "Type Keep@104 | QualifierUnstable | legacy | legacy",
            "Redecl moving@32 | QualifierUnstable | acme | acme | acme acme acme",
            "Type Keep@153 | QualifierUnstable | legacy | legacy",
            "Redecl m3@141 | QualifierUnstable | acme | acme | acme UnsupportedForm UnsupportedForm",
            "Type Keep@183 | QualifierUnstable | legacy | legacy",
            "Redecl m4@175 | QualifierUnstable | acme | acme | acme acme TrailingReturnForm",
            "Type Keep@226 | QualifierUnstable | legacy | legacy",
            "Redecl arr@215 | QualifierUnstable | acme | acme | acme acme TrailingReturnForm",
            "Type Keep@242 | ok | legacy | legacy",
            "Redecl m5@255 | QualifierUnstable | acme | QualifierGlues | acme acme acme",
        ],
    );
}
