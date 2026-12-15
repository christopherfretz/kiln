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

use super::member::clang;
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

fn check_edits(header: &str, program: &str, refusal: Option<(&str, &str, &str)>) {
    let sources = Sources::new(header, program);
    for compat in ["19", "22"] {
        clang(&sources, compat, program, None);
        if let Some((correct, wrong, diagnostic)) = refusal {
            let edited = program.replacen(correct, wrong, 1);
            assert_ne!(edited, program);
            clang(&sources, compat, &edited, Some(diagnostic));
        }
    }
}

fn split_header(header: &str) -> String {
    header.replace("/*M*/\n", "}\nnamespace acme {\n").replace("/*R*/\n", "}\nnamespace legacy {\n")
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
    let header = split_header(header);
    for declaration in [
        "int acme::moving()",
        "int ::acme::moving()",
        "int (::acme::moving)()",
        "auto ::acme::moving() -> int",
    ] {
        let edited = source
            .replace("int legacy::moving()", declaration)
            .replace("return legacy::moving()", "return acme::moving()");
        check_edits(
            &header,
            &edited,
            Some((declaration, "int legacy::moving()", "does not match any declaration")),
        );
    }
}

/// WP-5205 checks the interior of a moving declarator as written.
/// Qualifying the retained names first makes the declarators independently
/// certifiable, including in signatures, initializers and specializations.
#[test]
fn qualified_interiors_preserve_moving_declarators() {
    let header = "namespace legacy {
struct Keep {};
int keep();
/*M*/
int moving(::legacy::Keep);
extern int v;
struct S { void f(); };
struct Tag;
template<class T> int ft(T);
}
";
    let source = r#"#include "lookup.h"
int legacy::moving(::legacy::Keep) { return ::legacy::keep(); }
int legacy::v = ::legacy::keep();
void legacy::S::f() { ::legacy::Keep x; (void)x; }
struct legacy::Tag { ::legacy::Keep k; };
template<class T> int legacy::ft(T) { return sizeof(::legacy::Keep); }
template<> int legacy::ft<int>(int) { return sizeof(::legacy::Keep); }
"#;
    check(
        header,
        source,
        &[
            "Redecl moving@32 | QualifierUnstable | acme | acme | acme acme acme",
            "Redecl v@96 | QualifierUnstable | acme | acme | acme acme TrailingReturnForm",
            "Redecl f@134 | QualifierUnstable | acme | acme | acme acme acme",
            "Redecl Tag@184 | QualifierUnstable | acme | GccPortability | UnsupportedForm UnsupportedForm UnsupportedForm",
            "Redecl ft@241 | QualifierUnstable | acme | acme | acme acme acme",
            "SpecTarget ft@305 | QualifierUnstable | acme | acme | DeclarativeRow DeclarativeRow DeclarativeRow",
        ],
    );
    let edited = source.replace(" legacy::", " acme::")
        + "\nint legacy::keep() { return 7; }
           int main() { acme::S s; s.f(); acme::Tag tag{};
                        return acme::moving(tag.k) != 7 || acme::v != 7 || acme::ft(0) != 1; }\n";
    check_edits(
        &split_header(header),
        &edited,
        Some(("return ::legacy::keep()", "return keep()", "use of undeclared identifier")),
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
            "Redecl moving@32 | QualifierUnstable | QualifierUnstable | QualifierUnstable | QualifierUnstable QualifierUnstable QualifierUnstable",
            "Type Keep@157 | QualifierUnstable | legacy | legacy",
            "Type Mv@172 | ok | acme | acme",
            "Redecl helper@125 | QualifierUnstable | QualifierUnstable | QualifierUnstable | QualifierUnstable QualifierUnstable QualifierUnstable",
        ],
    );
    let edited_header =
        split_header(header).replace("int moving(Keep &", "int moving(legacy::Keep &");
    let edited = source
        .replace("legacy::moving(Keep", "acme::moving(legacy::Keep")
        .replace("{ Keep k2;", "{ legacy::Keep k2;")
        .replace("return keep()", "return legacy::keep()")
        .replace("legacy::helper", "acme::helper")
        .replace("sizeof(Keep)", "sizeof(legacy::Keep)")
        + "\nint legacy::keep() { return 3; }
           int main() { legacy::Keep k; acme::Mv m; return acme::moving(k, m, 4) != 9; }\n";
    check_edits(
        &edited_header,
        &edited,
        Some(("{ legacy::Keep k2;", "{ Keep k2;", "unknown type name 'Keep'")),
    );
    let decoys = "struct Keep {}; int keep() { return 40; }\n";
    let sources = Sources::new(&edited_header, &edited);
    for compat in ["19", "22"] {
        let original = format!("{decoys}{source}");
        Sources::new(header, &original).check(compat, |fe| {
            let rows = lines(fe, header, &original);
            for expected in [
                format!("Type Keep@{} | QualifierUnstable | legacy | legacy", decoys.len() + 39),
                format!("Expr keep@{} | QualifierUnstable | legacy | legacy", decoys.len() + 87),
            ] {
                assert!(rows.contains(&expected), "{rows:#?}");
            }
        });
        clang(&sources, compat, &format!("{decoys}{edited}"), None);
        clang(
            &sources,
            compat,
            &format!(
                "{decoys}{}",
                edited.replace("acme::moving(legacy::Keep", "acme::moving(Keep")
            ),
            Some("does not match any declaration"),
        );
        let wrong = edited
            .replace("return legacy::keep()", "return keep()")
            .replace("acme::moving(k, m, 4) != 9", "acme::moving(k, m, 4) != 46");
        clang(&sources, compat, &format!("{decoys}{wrong}"), None);
    }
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
            "Redecl v@32 | QualifierUnstable | QualifierUnstable | QualifierUnstable | QualifierUnstable QualifierUnstable TrailingReturnForm",
            "Expr keep@36 | QualifierUnstable | legacy | legacy",
            "Expr mv@45 | ok | acme | acme",
        ],
    );
    let edited = source.replace("legacy::v = keep()", "acme::v = legacy::keep()")
        + "\nint legacy::keep() { return 3; }
           int acme::mv() { return 5; }
           int main() { return acme::v != 8; }\n";
    check_edits(
        &split_header(header),
        &edited,
        Some(("acme::v = legacy::keep()", "acme::v = keep()", "use of undeclared identifier")),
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
            "Nns S@33 | QualifierUnstable | QualifierUnstable | QualifierUnstable",
            "Type Keep@38 | QualifierUnstable | legacy | legacy",
            "Redecl m@36 | QualifierUnstable | QualifierUnstable | QualifierUnstable | QualifierUnstable QualifierUnstable QualifierUnstable",
            "Redecl k@80 | QualifierUnstable | QualifierUnstable | QualifierUnstable | QualifierUnstable QualifierUnstable TrailingReturnForm",
            "Type Keep@91 | QualifierUnstable | legacy | legacy",
            "Redecl In@116 | QualifierUnstable | QualifierUnstable | GccPortability | DeclaratorId DeclaratorId DeclaratorId",
            "Type Keep@121 | QualifierUnstable | legacy | legacy",
            "Nns S@140 | QualifierUnstable | acme | acme",
            "Redecl f@158 | QualifierUnstable | acme | acme | acme UnsupportedForm UnsupportedForm",
            "Type S@208 | QualifierUnstable | acme | acme",
            "Redecl km@201 | ok | legacy | legacy | legacy legacy legacy",
            "Redecl kk@242 | ok | legacy | legacy | legacy legacy TrailingReturnForm",
        ],
    );
    let header = split_header(header).replace("void m(Keep)", "void m(legacy::Keep)");
    let edited = source
        .replace("legacy::S", "acme::S")
        .replace("m(Keep) { Keep x", "m(legacy::Keep) { legacy::Keep x")
        .replace("sizeof(Keep)", "sizeof(legacy::Keep)")
        .replace("{ Keep k;", "{ legacy::Keep k;")
        .replace("{ S s;", "{ acme::S s;")
        .replace("sizeof(S)", "sizeof(acme::S)")
        + "\nint main() { legacy::Keep k; acme::S s; k.km(); s.m(k);
                         return acme::S::k != sizeof(legacy::Keep); }\n";
    check_edits(
        &header,
        &edited,
        Some(("m(legacy::Keep) { legacy::Keep x", "m(legacy::Keep) { Keep x", "unknown type name")),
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
            "Redecl Fwd@35 | QualifierUnstable | QualifierUnstable | GccPortability | UnsupportedForm UnsupportedForm UnsupportedForm",
            "Type Keep@41 | QualifierUnstable | legacy | legacy",
            "Redecl E@71 | QualifierUnstable | QualifierUnstable | GccPortability | UnsupportedForm UnsupportedForm UnsupportedForm",
            "Type Keep@92 | QualifierUnstable | legacy | legacy",
            "Redecl KFwd@116 | ok | legacy | GccPortability | UnsupportedForm UnsupportedForm UnsupportedForm",
            "Type Fwd@123 | QualifierUnstable | acme | acme",
        ],
    );
    let edited = source
        .replace("legacy::Fwd { Keep", "acme::Fwd { legacy::Keep")
        .replace("legacy::E : int { a = sizeof(Keep)", "acme::E : int { a = sizeof(legacy::Keep)")
        .replace("KFwd { Fwd", "KFwd { acme::Fwd")
        + "\nint main() { legacy::KFwd f{nullptr}; return f.f != nullptr; }\n";
    check_edits(
        &split_header(header),
        &edited,
        Some(("acme::Fwd { legacy::Keep", "legacy::Fwd { legacy::Keep", "no struct named 'Fwd'")),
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
            "Nns Tm@51 | QualifierUnstable | QualifierUnstable | QualifierUnstable",
            "Type Keep@64 | QualifierUnstable | legacy | legacy",
            "Redecl m@58 | QualifierUnstable | QualifierUnstable | QualifierUnstable | QualifierUnstable QualifierUnstable QualifierUnstable",
            "Redecl k@120 | QualifierUnstable | QualifierUnstable | QualifierUnstable | QualifierUnstable QualifierUnstable TrailingReturnForm",
            "SpecTarget Tm@164 | QualifierUnstable | QualifierUnstable | GccPortability | DeclarativeRow DeclarativeRow DeclarativeRow",
            "Type Keep@174 | QualifierUnstable | legacy | legacy",
            "SpecTarget Tm@209 | QualifierUnstable | acme | acme | DeclarativeRow DeclarativeRow DeclarativeRow",
            "Redecl ft@249 | QualifierUnstable | QualifierUnstable | QualifierUnstable | QualifierUnstable QualifierUnstable QualifierUnstable",
            "SpecTarget ft@303 | QualifierUnstable | QualifierUnstable | QualifierUnstable | DeclarativeRow DeclarativeRow DeclarativeRow",
            "SpecTarget ft@362 | QualifierUnstable | acme | acme | DeclarativeRow DeclarativeRow DeclarativeRow",
            "Redecl vt@408 | QualifierUnstable | QualifierUnstable | QualifierUnstable | QualifierUnstable QualifierUnstable TrailingReturnForm",
            "Type Keep@420 | QualifierUnstable | legacy | legacy",
            "Redecl m@465 | ok | legacy | legacy | legacy legacy legacy",
            "SpecTarget KT@517 | ok | legacy | GccPortability | DeclarativeRow DeclarativeRow DeclarativeRow",
        ],
    );
    let edited = source
        .replace("legacy::Tm", "acme::Tm")
        .replace("legacy::ft", "acme::ft")
        .replace("legacy::vt", "acme::vt")
        .replace("{ Keep k;", "{ legacy::Keep k;")
        .replace("sizeof(Keep)", "sizeof(legacy::Keep)")
        .replace("{ Tm<", "{ acme::Tm<")
        + "\nint main() { legacy::KT<char> k; k.m(); return acme::ft(1L) != 1 || acme::vt<int> != 1; }\n";
    check_edits(
        &split_header(header),
        &edited,
        Some((
            "template<> struct acme::Tm<int>",
            "template<> struct legacy::Tm<int>",
            "no template named 'Tm'",
        )),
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
    let header = split_header(header).replace("int moving(Keep)", "int moving(legacy::Keep)");
    let edited = source
        .replace("legacy::moving", "acme::moving")
        .replace("legacy::S", "acme::S")
        .replace("legacy::ft", "acme::ft")
        + "\nint main() { return 0; }\n";
    check_edits(
        &header,
        &edited,
        Some((
            "friend int acme::moving",
            "friend int legacy::moving",
            "does not match any declaration",
        )),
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
            "Redecl moving@101 | QualifierUnstable | QualifierUnstable | QualifierUnstable | QualifierUnstable QualifierUnstable QualifierUnstable",
            "Type Keep@108 | QualifierUnstable | legacy | legacy",
            "Redecl deep@145 | QualifierUnstable | QualifierUnstable | QualifierUnstable | QualifierUnstable QualifierUnstable QualifierUnstable",
            "Type Keep@150 | QualifierUnstable | legacy | legacy",
            "Redecl moving@177 | QualifierUnstable | acme | acme | acme UnsupportedForm UnsupportedForm",
        ],
    );
    let header = split_header(header).replace("(Keep)", "(legacy::Keep)");
    let edited = source
        .replace("namespace legacy {\n/*ALL*/", "namespace acme {")
        .replace("int moving(Keep)", "int moving(legacy::Keep)")
        .replace("legacy::moving(Keep)", "acme::moving(legacy::Keep)")
        .replace("legacy::sub::deep(Keep)", "acme::sub::deep(legacy::Keep)")
        .replace("int L::moving", "int acme::moving")
        + "\nint main() { return acme::moving({}) + acme::sub::deep({}); }\n";
    check_edits(
        &header,
        &edited,
        Some((
            "int acme::moving(legacy::Keep);",
            "int L::moving(legacy::Keep);",
            "does not match any declaration",
        )),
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
    let header = split_header(header).replace("int moving(Keep)", "int moving(legacy::Keep)");
    let edited = source.replace("legacy::moving", "acme::moving")
        + "\nint legacy::keep() { return 3; }
           int acme::mv() { return 5; }
           int main() { return acme::moving({9}) != 17; }\n";
    check_edits(
        &header,
        &edited,
        Some(("using namespace legacy;", "", "unknown type name 'Keep'")),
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
            "Redecl f@32 | QualifierUnstable | acme | acme | acme acme acme",
        ],
    );
    let header = split_header(header).replace("g(A, Keep)", "g(A, legacy::Keep)");
    let edited = source
        .replace("legacy::f", "acme::f")
        .replace("legacy::g(A, Keep)", "acme::g(A, legacy::Keep)")
        + "\nint main() { return f(acme::A{}) + g(acme::A{}, legacy::Keep{}) != 3; }\n";
    check_edits(
        &header,
        &edited,
        Some(("int acme::g(A, legacy::Keep)", "int acme::g(A, Keep)", "unknown type name")),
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
            "Type Keep@37 | QualifierUnstable | QualifierUnstable | QualifierUnstable",
            "Expr mv@52 | QualifierUnstable | QualifierUnstable | QualifierUnstable",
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
    let good = source.replace("namespace legacy", "namespace acme")
        + "\nint main() { return acme::sub::deep(); }\n";
    check_edits(
        &split_header(header),
        &good,
        Some((
            "namespace acme {\nint sub::deep()",
            "namespace legacy {\nint acme::sub::deep()",
            "does not enclose namespace",
        )),
    );
}

#[test]
fn definition_in_a_moved_opening_cannot_follow_a_retained_owner() {
    let header = "namespace legacy {\nnamespace sub { int stay(); }\n}\n";
    let source = "#include \"lookup.h\"\n\
namespace legacy {\n\
/*ALL*/\n\
int sub::stay() { return 7; }\n\
}\n";
    for compat in ["19", "22"] {
        Sources::new(header, source).check(compat, |fe| {
            let got = lines(fe, header, source);
            assert!(
                got.iter().any(|row| row.starts_with("Redecl stay@")
                    && row
                        .contains("| QualifierUnstable | QualifierUnstable | QualifierUnstable |")),
                "{got:#?}"
            );
        });
    }
    let edited = source
        .replace("int sub::stay()", "int legacy::sub::stay()")
        .replace("namespace legacy {", "namespace acme {")
        + "\nint main() { return legacy::sub::stay() != 7; }\n";
    let controls = Sources::new(header, &edited);
    for compat in ["19", "22"] {
        clang(&controls, compat, &edited, Some("does not enclose namespace"));
        clang(&controls, compat, &edited.replace("namespace acme {", "namespace legacy {"), None);
    }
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
    check(
        header,
        source,
        &[
            "Redecl v@32 | QualifierUnstable | QualifierUnstable | QualifierUnstable | QualifierUnstable QualifierUnstable TrailingReturnForm",
            "Type Keep@41 | QualifierUnstable | legacy | legacy",
            "Expr mv@68 | ok | acme | acme",
            "Expr mv@136 | ok | acme | acme",
            "Expr keep@143 | QualifierUnstable | legacy | legacy",
            "Redecl moving@97 | QualifierUnstable | QualifierUnstable | QualifierUnstable | QualifierUnstable QualifierUnstable QualifierUnstable",
        ],
    );
    let edited = source
        .replace("legacy::v", "acme::v")
        .replace("legacy::moving", "acme::moving")
        .replace("Keep k{3}", "legacy::Keep k{3}")
        .replace("keep()", "legacy::keep()")
        + "\nint legacy::keep() { return 7; }
           int acme::mv() { return 11; }
           int main() { return acme::moving() != 18 || acme::v != 21; }\n";
    check_edits(
        &split_header(header),
        &edited,
        Some(("legacy::Keep k{3}", "Keep k{3}", "unknown type name")),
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
            "Redecl user@32 | QualifierUnstable | QualifierUnstable | QualifierUnstable | QualifierUnstable QualifierUnstable QualifierUnstable",
            "Expr le@65 | QualifierUnstable | QualifierUnstable | QualifierUnstable",
            "Redecl both@85 | QualifierUnstable | acme | acme | acme acme acme",
            "Expr lm@118 | ok | QualifierUnstable | QualifierUnstable",
        ],
    );
    for compat in ["19", "22"] {
        Sources::new(header, source).check(compat, |fe| {
            let ast = fe.ast;
            let (edited, segments) = plan(fe, header, source);
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &edited,
                &segments,
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let ordinary = |name| {
                let sym = ast.symbols().intern(name);
                ast.decls
                    .ids()
                    .find(|&d| {
                        ast.decls.get(d).kind() == DeclKind::Function
                            && ast.decls.get(d).name().as_ident() == Some(sym)
                            && !ast.is_block_scope_extern(d)
                    })
                    .unwrap()
            };
            let le = ordinary("le");
            let block = ast.redecls_of(le).find(|&d| ast.is_block_scope_extern(d)).unwrap();
            let redecls = session.split_redeclarations(le).unwrap();
            let [moved] = redecls.as_slice().unwrap() else {
                panic!("expected one moved declaration, got {redecls:?}");
            };
            assert_eq!(moved.decl, block);
            assert_eq!(moved.side, SplitSide::Moved);
            let same_side = session.split_redeclarations(ordinary("lm")).unwrap();
            assert_eq!(same_side.as_slice(), Some(&[][..]));
        });
    }
    let edited = source
        .replace(
            "int legacy::user() { extern int le(); return le(); }",
            "int acme::user() { return legacy::le(); }",
        )
        .replace("legacy::both", "acme::both")
        + "\nint legacy::le() { return 1; }
           int acme::lm() { return 2; }
           int main() { return acme::user() + acme::both() != 3; }\n";
    check_edits(
        &split_header(header),
        &edited,
        Some(("return legacy::le();", "extern int le(); return le();", "undefined reference")),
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
        &[
            "Redecl f@32 | ok | legacy | legacy | legacy legacy legacy",
            "Type A@34 | ok | legacy | legacy",
            "Expr mv@46 | QualifierUnstable | acme | acme",
        ],
    );
    let edited = source.replace("return mv();", "return acme::mv();")
        + "\nint acme::mv() { return 9; }
           int main() { return f(legacy::A{}) != 9; }\n";
    check_edits(
        &split_header(header),
        &edited,
        Some(("return acme::mv();", "return mv();", "use of undeclared identifier")),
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
            "Redecl moving@32 | QualifierUnstable | QualifierUnstable | QualifierUnstable | QualifierUnstable QualifierUnstable QualifierUnstable",
            "Type Keep@153 | QualifierUnstable | legacy | legacy",
            "Redecl m3@141 | QualifierUnstable | QualifierUnstable | QualifierUnstable | QualifierUnstable UnsupportedForm UnsupportedForm",
            "Type Keep@183 | QualifierUnstable | legacy | legacy",
            "Redecl m4@175 | QualifierUnstable | QualifierUnstable | QualifierUnstable | QualifierUnstable QualifierUnstable QualifierUnstable",
            "Type Keep@226 | QualifierUnstable | legacy | legacy",
            "Redecl arr@215 | QualifierUnstable | QualifierUnstable | QualifierUnstable | QualifierUnstable QualifierUnstable TrailingReturnForm",
            "Type Keep@242 | ok | legacy | legacy",
            "Redecl m5@255 | QualifierUnstable | acme | QualifierGlues | acme acme acme",
        ],
    );
    let header = split_header(header).replace("Keep", "legacy::Keep").replacen(
        "struct legacy::Keep",
        "struct Keep",
        1,
    );
    let edited = source
        .replace("(Keep", "(legacy::Keep")
        .replace("sizeof(Keep)", "sizeof(legacy::Keep)")
        .replace(" = Keep()", " = legacy::Keep()")
        .replace("-> Keep", "-> legacy::Keep")
        .replace("= keep()", "= legacy::keep()")
        .replace("legacy::m", "acme::m")
        .replace("legacy::arr", "acme::arr")
        + "\nint legacy::keep() { return 13; }
           int main() {
             legacy::Keep k{};
             int a[sizeof(k)]{};
             return acme::moving(&k, &a) != 13;
           }\n";
    check_edits(&header, &edited, Some(("-> legacy::Keep", "-> Keep", "unknown type name 'Keep'")));
}

#[test]
fn directly_and_indirectly_written_inline_members() {
    let header = "namespace legacy {\nint keep();\n/*M*/\ninline namespace v1 { int a(); int b(); struct Tag; }\n}\n";
    let source = "#include \"lookup.h\"\n\
int legacy::v1::a() { return keep(); }\n\
int legacy::b() { return a(); }\n\
struct legacy::Tag {};\n";
    for compat in ["19", "22"] {
        Sources::new(header, source).check(compat, |fe| {
            let got = lines(fe, header, source);
            assert!(
                got.iter().any(|row| row.starts_with("Redecl a@")
                    && row.ends_with("QualifierUnstable QualifierUnstable QualifierUnstable"))
                    && got.iter().any(|row| row.starts_with("Redecl b@")
                        && row.ends_with("acme::v1 acme::v1 acme::v1")),
                "{got:#?}"
            );
        });
    }
    let edited = source
        .replace("legacy::v1::a()", "acme::v1::a()")
        .replace("legacy::b()", "acme::b()")
        .replace("return keep()", "return legacy::keep()")
        .replace("legacy::Tag", "acme::Tag")
        + "\nint legacy::keep() { return 7; }\nint main() { return acme::b() != 7; }\n";
    check_edits(
        &split_header(header),
        &edited,
        Some(("acme::b()", "legacy::b()", "does not match any declaration")),
    );
}

#[test]
fn variable_specializations_and_retained_instantiations() {
    let header = "namespace legacy {\nstruct Keep {};\ntemplate<class T> T held{};\n/*M*/\ntemplate<class T> extern int value;\n}\n";
    let source = "#include \"lookup.h\"\n\
template<class T> int legacy::value = sizeof(Keep);\n\
template<class T> int legacy::value<T*> = sizeof(Keep) + 2;\n\
template<> int legacy::value<char> = sizeof(Keep) + 4;\n\
template int legacy::value<long>;\n\
template int legacy::held<int>;\n";
    for compat in ["19", "22"] {
        Sources::new(header, source).check(compat, |fe| {
            let got = lines(fe, header, source);
            let specializations: Vec<_> =
                got.iter().filter(|row| row.starts_with("SpecTarget value@")).collect();
            assert_eq!(specializations.len(), 3, "{got:#?}");
            // Both definitions need a separate edit to Keep. The explicit
            // instantiation has no such reference.
            for row in specializations {
                let explicit = row.starts_with(&format!(
                    "SpecTarget value@{} ",
                    source.find("value<long>").unwrap()
                ));
                let expected = if explicit {
                    "| QualifierUnstable | acme | acme |"
                } else {
                    "| QualifierUnstable | QualifierUnstable | QualifierUnstable |"
                };
                assert!(row.contains(expected), "{row}");
            }
            assert!(
                got.iter().any(|row| row.starts_with("SpecTarget held@")
                    && row.contains("| ok | legacy | legacy |")),
                "{got:#?}"
            );
        });
    }
    let edited = source
        .replace("legacy::value", "acme::value")
        .replace("sizeof(Keep)", "sizeof(legacy::Keep)")
        + "\nint main() { return acme::value<long> != 1 || acme::value<int*> != 3
             || acme::value<char> != 5 || legacy::held<int> != 0; }\n";
    check_edits(
        &split_header(header),
        &edited,
        Some((
            "template int acme::value<long>;",
            "template int legacy::value<long>;",
            "does not refer",
        )),
    );
}
