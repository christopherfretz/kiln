//! Candidate spellings and their replay at a written name.
mod scratch;

use std::fmt::Write as _;

use kiln_ast::{DeclId, names::DeclName, written_refs::WrittenRefId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::spelling::*;

fn spelling_options() -> FrontEndOptions {
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.written_ref_marks = true;
    opts.ns_layout = true;
    opts.decl_extents = true;
    opts.pp_record = true;
    opts
}

fn parse<T: Send>(text: &str, visit: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send) -> T {
    let dir = scratch::scratch("spell");
    let file = dir.join("unit.cpp");
    std::fs::write(&file, text).unwrap();
    let opts = spelling_options();
    let line = ["-std=c++20", "-fsyntax-only", file.to_str().unwrap()].map(str::to_owned);
    run_front_end("kiln++", &line, opts, visit).unwrap().value.unwrap()
}

fn at(fe: &FrontEnd<'_, '_>, offset: usize) -> (WrittenRefId, Site) {
    let (id, r) = fe
        .ast
        .written_refs
        .iter()
        .find(|(_, r)| {
            fe.sm
                .offset_of(fe.sm.spelling_loc(r.range.lo))
                .is_some_and(|(_, i)| i as usize == offset)
        })
        .unwrap_or_else(|| panic!("no row at {offset}"));
    (id, Site { range: r.range, role: Some(r.role) })
}
fn named(fe: &FrontEnd<'_, '_>, name: &str) -> DeclId {
    let n = DeclName::ident(fe.ast.symbols().intern(name));
    fe.ast
        .decls
        .ids()
        .find(|&d| fe.ast.decls.get(d).name() == n)
        .unwrap_or_else(|| panic!("no {name}"))
}
// In the snapshots _ stands for the unchanged terminal, * marks the
// original spelling. Check the invariant fields here for every entry.
fn report(list: &SpellingList, fe: &FrontEnd<'_, '_>) -> String {
    let site = &list.site;
    assert!(!site.selection_at_instantiation);
    let mut text = format!(
        "{:?} {:?} {:?} {}{}{}{}",
        site.role,
        site.class,
        site.calibration,
        if site.written_rooted { "::" } else { "" },
        site.written_components,
        if site.in_macro_argument { " arg" } else { "" },
        if site.unit_has_errors { " errors" } else { "" }
    );
    for c in &list.candidates {
        assert_eq!(c.text.replaced, site.written_components);
        assert_eq!(c.several_scopes, SeveralScopes::NotComputed);
        let mut prefix = if c.text.rooted { "::".to_owned() } else { String::new() };
        for &s in &c.text.components {
            prefix.push_str(fe.ast.symbols().as_str(s));
            prefix.push_str("::");
        }
        write!(
            text,
            " | {prefix}_{} {:?} {:?} {:?} {:?} {:?}",
            if c.as_written { "*" } else { "" },
            c.decided,
            c.proved,
            c.via,
            c.adl,
            c.glues
        )
        .unwrap();
    }
    text
}

// The first declaration with this name is K, independently of the
// session's index and the binding at the marked occurrence.
fn check(program: &str, expected: &str) {
    let offset = program.find('@').unwrap();
    let source = program.replace('@', "");
    let name =
        source[offset..].split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap();
    parse(&source, |fe| {
        let query = SpellingSession::new(fe).unwrap();
        let (id, site) = at(fe, offset);
        let wanted = named(fe, name);
        let answer = query.spellings_at(&site, wanted);
        assert_eq!(query.spellings_at(&Site { role: None, ..site }, wanted), answer);
        assert_eq!(query.spellings_at(&site, wanted), answer);
        let actual = match answer {
            Ok(list) => {
                assert_eq!(list.site.row, Some(id));
                report(&list, fe)
            }
            Err(e) => e.word().to_owned(),
        };
        assert_eq!(actual, expected, "{program}");
    });
}

#[test]
fn bare_relative_full_rooted_and_alias() {
    check(
        "namespace a { namespace b {int v;} using namespace b; int q=@v; }",
        "Expr Plain Agrees 0 | _* Binds Entity UsingDirective Same No | b::_ Binds Entity Direct Same No | a::b::_ Binds Entity Direct Same No | ::a::b::_ Binds Entity Direct Same No",
    );
    check(
        "namespace a {int v;} namespace b=a; int q=b::@v;",
        "Expr Plain Agrees 1 | b::_* Binds Entity Direct Same No | a::_ Binds Entity Direct Same No | ::a::_ Binds Entity Direct Same No",
    );
    check(
        "namespace n{int v;} int g(){return ::n::@v;}",
        "Expr Plain Agrees ::1 | n::_ Binds Entity Direct Same No | ::n::_* Binds Entity Direct Same No",
    );
}

#[test]
fn shadowed_or_unanswerable() {
    check(
        "namespace a {int v;} namespace z {namespace a {int v;} int q=a::@v;}",
        "Expr Plain Agrees 1 | ::a::_ Binds Entity Direct Same No",
    );
    check(
        "int v; int g(){int v;return @v;}",
        "Expr Plain Blocked 0 | _* Undecided(LocalScope) Entity Direct Same No | ::_ Binds Entity Direct Same No",
    );
    check(
        "namespace a{int v;} int g(){int v;return @v;}",
        "Expr Plain Blocked 0 | _* Undecided(LocalScope) Entity Direct Same No | a::_ Binds Entity Direct Same No | ::a::_ Binds Entity Direct Same No",
    );
}

#[test]
fn inline_and_unnamed() {
    check(
        "namespace a {inline namespace b {int v;}} int q=a::@v;",
        "Expr Plain Agrees 1 | a::_* Binds Entity Direct Same No | ::a::_ Binds Entity Direct Same No | a::b::_ Binds Entity Direct Same No | ::a::b::_ Binds Entity Direct Same No",
    );
    check(
        "namespace a {inline namespace b {int v;} int v;} int q=a::b::@v;",
        "Expr Plain Agrees 2 | a::b::_* Binds Entity Direct Same No | ::a::b::_ Binds Entity Direct Same No",
    );
    check(
        "namespace a {namespace {int v;}} int q=a::@v;",
        "Expr Plain Agrees 1 | a::_* Binds Entity UsingDirective Same No | ::a::_ Binds Entity UsingDirective Same No",
    );
    check("namespace a {namespace {int v;} int v;} int q=a::@v;", "Unnameable/UnnamedNamespace");
}

#[test]
fn the_role_selects_the_lookup() {
    for (program, role) in [
        ("namespace a {enum E{v};} int q=a::@v;", "Expr"),
        ("namespace a {struct I{};} a::@I f();", "Type"),
        ("namespace a {struct I{static int k;};} int g(){return a::@I::k;}", "Nns"),
        ("namespace a {struct I{};} struct C: a::@I{};", "Base"),
        ("namespace a {template<class>struct I{};} a::@I<int> x;", "Template"),
        ("namespace a {template<class> concept C=true;} static_assert(a::@C<int>);", "Concept"),
        ("namespace a {namespace b {}} using namespace a::@b;", "UsingDirective"),
        ("namespace a {namespace b {}} namespace c=a::@b;", "NamespaceAlias"),
    ] {
        check(
            program,
            &format!(
                "{role} Plain Agrees 1 | a::_* Binds Entity Direct Same No | ::a::_ Binds Entity Direct Same No"
            ),
        );
    }
}

#[test]
fn recovery_replays_even_the_original() {
    check(
        "void run(int); namespace n {void run(int,int); void g(){@run(1);}}",
        "Expr Call Skipped(Unresolved) 0 errors | ::_ Binds LookupSetOnly Direct Ends No",
    );
    check(
        "namespace n {void run(const char*); void run(double*); void g(){@run(1);}}",
        "Expr Call Skipped(Unresolved) 0 errors | _* Binds LookupSetOnly Direct Same No | n::_ Binds LookupSetOnly Direct Ends No | ::n::_ Binds LookupSetOnly Direct Ends No",
    );
    check(
        "namespace legacy {void run(int);} namespace acme {void run(int,int); void go(){@run(1);}}",
        "Expr Call Skipped(Unresolved) 0 errors | legacy::_ Binds LookupSetOnly Direct Ends No | ::legacy::_ Binds LookupSetOnly Direct Ends No",
    );
    // With one conversion failure the parser still records the selected function.
    check(
        "namespace legacy {void run(int);} namespace acme {void run(const char*); void go(){@run(1);}}",
        "Expr Call Agrees 0 errors | legacy::_ Binds LookupSetOnly Direct Ends No | ::legacy::_ Binds LookupSetOnly Direct Ends No",
    );
}

#[test]
fn function_membership_specialization_and_adl() {
    check(
        "namespace n {void run(int);void run(float);} using namespace n; void g(){n::@run(1);}",
        "Expr Call Agrees 1 | _ Binds LookupSetOnly UsingDirective Starts No | n::_* Binds LookupSetOnly Direct Same No | ::n::_ Binds LookupSetOnly Direct Same No",
    );
    check(
        "namespace n {template<class T> int f(T);} int q=n::@f(1);",
        "Expr Call Agrees 1 | n::_* Binds LookupSetOnly Direct Same No | ::n::_ Binds LookupSetOnly Direct Same No",
    );
    check(
        "int run(double); namespace n{struct A {friend int run(A);};} int g(n::A a){return @run(a);}",
        "Expr Call Skipped(FoundByAdl) 0 | _* Binds LookupSetOnly Direct Same No | ::_ Binds LookupSetOnly Direct Ends No",
    );
    check(
        "namespace n{struct A {friend int run(A);};} int g(n::A a){return @run(a);}",
        "Unnameable/HiddenFriend",
    );
    check(
        "namespace n{int run(int);} auto p=&n::@run;",
        "Expr Plain Agrees 1 | n::_* Binds LookupSetOnly Direct Same No | ::n::_ Binds LookupSetOnly Direct Same No",
    );
}

#[test]
fn root_boundary() {
    check(
        "using Ret=int; namespace a{struct I {int f();};} Ret a::@I::f(){return 0;}",
        "Nns Plain Agrees 1 | a::_* Binds Entity Direct Same No | ::a::_ Binds Entity Direct Same Yes",
    );
    check(
        "namespace a{struct I {}; } template<class T> a::@I f();",
        "Type Plain Agrees 1 | a::_* Binds Entity Direct Same No | ::a::_ Binds Entity Direct Same Yes",
    );
    check(
        "namespace a {int v;} int g(){return (a::@v);}",
        "Expr Plain Agrees 1 | a::_* Binds Entity Direct Same No | ::a::_ Binds Entity Direct Same No",
    );
}

#[test]
fn macro_landings() {
    for arg in ["ID(n::@v)", "OUTER(n::@v)"] {
        check(
            &format!(
                "#define ID(x) x\n#define OUTER(x) ID(x)\nnamespace n{{int v;}} int g(){{return {arg};}}"
            ),
            "Expr Plain Agrees 1 arg | _ Undecided(LocalScope) Entity Direct Same NotChecked | n::_* Binds Entity Direct Same NotChecked | ::n::_ Binds Entity Direct Same NotChecked",
        );
    }
    check("#define BAD n::@v\nnamespace n{int v;} int g(){return BAD;}", "MacroBody");
}

#[test]
fn named_refusals() {
    check("int q=@v; int v;", "DeclaredLater");
    check("namespace n { struct stat{}; int stat(int); } n::@stat s;", "HiddenInOwnScope");
    check(
        "namespace acme { int v; inline namespace old { int v; } } int x = acme::@v;",
        "Ambiguous",
    );
    check("namespace a {struct I{static int k;};} int g(){return a::I::@k;}", "NotLeader");
    check("struct S {int k; int g(){return @k;}};", "MemberAccess");
    check("struct S {int k;}; int g(S s){return s.@k;}", "MemberAccess");
    check("namespace n{int v;} using n::@v;", "Later/UsingDecl");
    check("struct I { I(); }; I::@I(){}", "SpecialName");
    let src = "struct S {}; int operator+(S,S); int g(S s){return s+s;}";
    parse(src, |fe| {
        let q = SpellingSession::new(fe).unwrap();
        let (_, site) = at(fe, src.rfind('+').unwrap());
        assert_eq!(q.spellings_at(&site, named(fe, "S")).unwrap_err().word(), "NoNameWritten");
    });
    let src = "int v; int k; int q=v;";
    parse(src, |fe| {
        let q = SpellingSession::new(fe).unwrap();
        let (_, site) = at(fe, src.rfind('v').unwrap());
        assert_eq!(q.spellings_at(&site, named(fe, "k")).unwrap_err().word(), "NotDenoted");
    });
}

#[test]
fn denotable_preserves_entries_and_contexts() {
    use kiln_ast::decl::DeclKind;
    let src = "namespace n {int v;} using n::v; namespace alias=n;
          struct I {int m; friend void hidden(I);}; static void local();
          namespace {int internal;} int g(){int automatic;return v;}";
    parse(src, |fe| {
        let ast = fe.ast;
        let q = SpellingSession::new(fe).unwrap();
        let all = |name| q.denotable(DeclName::ident(ast.symbols().intern(name)));
        let v = named(fe, "v");
        let shadow = ast
            .decls
            .ids()
            .find(|&d| ast.decls.get(d).kind() == DeclKind::UsingShadow && ast.strip_shadow(d) == v)
            .unwrap();
        let n = named(fe, "n");
        let direct = Denoted { entity: v, found: v, context: n, in_class: false, adl_only: false };
        assert_eq!(all("v"), [direct, Denoted { found: shadow, context: ast.tu, ..direct }]);
        for (name, in_class, adl_only) in [
            ("alias", false, false),
            ("m", true, false),
            ("local", false, false),
            ("internal", false, false),
            ("hidden", false, true),
        ] {
            let d = named(fe, name);
            let context = ast.decls.get(d).ctx().unwrap();
            assert_eq!(
                all(name),
                [Denoted { entity: d, found: d, context, in_class, adl_only }],
                "{name}"
            );
        }
        assert!(all("automatic").is_empty());
        let (id, site) = at(fe, src.rfind('v').unwrap());
        let list = q.spellings_at(&site, shadow).unwrap();
        assert_eq!(list, q.spellings_at(&site, v).unwrap());
        assert_eq!(list.site.row, Some(id));
        let using = ast.shadow_using(shadow).unwrap();
        assert_eq!(
            report(&list, fe),
            format!(
                "Expr Plain Agrees 0 | _* Binds Entity UsingDeclaration({using:?}) Same No | n::_ Binds Entity Direct Same No | ::n::_ Binds Entity Direct Same No"
            )
        );
    });
}

#[test]
fn refusal_words() {
    use SpellingRefusal as R;
    use kiln_source::Span;
    for (refusal, word) in [
        (R::UnitNotUsable, "UnitNotUsable"),
        (R::NoSuchSite, "NoSuchSite"),
        (R::NotLeader { leader: Span::INVALID }, "NotLeader"),
        (R::MemberAccess, "MemberAccess"),
        (R::SpecialName, "SpecialName"),
        (R::NoNameWritten, "NoNameWritten"),
        (R::MacroBody, "MacroBody"),
        (R::Dependent, "Dependent"),
        (R::NotDenoted, "NotDenoted"),
        (R::Unnameable(Unnameable::Label), "Unnameable/Label"),
        (R::Unnameable(Unnameable::UnnamedNamespace), "Unnameable/UnnamedNamespace"),
        (R::Unnameable(Unnameable::HiddenFriend), "Unnameable/HiddenFriend"),
        (R::Unnameable(Unnameable::Local), "Unnameable/Local"),
        (R::Unnameable(Unnameable::TemplateParameter), "Unnameable/TemplateParameter"),
        (R::Unnameable(Unnameable::Unnamed), "Unnameable/Unnamed"),
        (R::DeclaredLater, "DeclaredLater"),
        (R::HiddenInOwnScope, "HiddenInOwnScope"),
        (R::Ambiguous, "Ambiguous"),
        (R::NoCandidate { disproofs: vec![] }, "NoCandidate"),
        (R::Undecided(Undecided::ReplayDisagrees), "Undecided/ReplayDisagrees"),
        (R::Undecided(Undecided::View), "Undecided/View"),
        (R::Later(Later::ScopedEnumerator), "Later/ScopedEnumerator"),
        (R::Later(Later::ClassMember), "Later/ClassMember"),
        (R::Later(Later::UsingDecl), "Later/UsingDecl"),
        (R::Later(Later::Declarator), "Later/Declarator"),
        (R::Later(Later::Friend), "Later/Friend"),
        (R::Later(Later::MemInit), "Later/MemInit"),
        (R::Later(Later::ClosedDependentCall), "Later/ClosedDependentCall"),
    ] {
        assert_eq!(refusal.word(), word);
    }
}

// Start and end of the prefix to replace. All the declarations of interest
// precede the site, so their source locations identify them across parses.
fn confirm(program: &str) {
    let (before, rest) = program.split_once('[').unwrap();
    let (written, after) = rest.split_once(']').unwrap();
    let name = after.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap();
    let source = format!("{before}{written}{after}");
    let (wanted_at, forms) = parse(&source, |fe| {
        let q = SpellingSession::new(fe).unwrap();
        let (_, site) = at(fe, before.len() + written.len());
        let wanted = named(fe, name);
        let list = q.spellings_at(&site, wanted).unwrap();
        let mut forms = vec![];
        for c in list.candidates {
            if c.decided != Decided::Binds || c.glues != Glue::No {
                continue;
            }
            let mut prefix = if c.text.rooted { "::".to_owned() } else { String::new() };
            for s in c.text.components {
                prefix.push_str(s.as_str(fe.ast.symbols()));
                prefix.push_str("::");
            }
            if prefix != written {
                forms.push(prefix);
            }
        }
        (fe.sm.offset_of(fe.ast.decls.get(wanted).loc()).unwrap().1, forms)
    });
    assert!(!forms.is_empty(), "{program}");
    for prefix in forms {
        let edited = format!("{before}{prefix}{after}");
        parse(&edited, |fe| {
            let (id, _) = at(fe, before.len() + prefix.len());
            let row = fe.ast.written_refs.get(id);
            assert_eq!(row.flags & kiln_ast::written_refs::REF_UNRESOLVED, 0, "{edited}");
            let decl = fe.ast.first(fe.ast.strip_shadow(row.entity.unwrap()));
            assert_eq!(
                fe.sm.offset_of(fe.ast.decls.get(decl).loc()).unwrap().1,
                wanted_at,
                "{edited}"
            );
        });
    }
}

#[test]
fn writing_the_candidates_and_parsing_again_finds_the_wanted_entity() {
    for program in [
        "namespace a { namespace b {int v;} using namespace b; int q=[]v; }",
        "namespace a {int v;} namespace z {namespace a {int v;} int q=[a::]v;}",
        "int v; int g(){int v;return []v;}",
        "namespace a {inline namespace b {int v;}} int q=[a::b::]v;",
        "namespace a {enum E{v};} int q=[a::]v;",
        "namespace n {void run(int);void run(float);} using namespace n; void g(){[n::]run(1);}",
        "namespace a {int v;} namespace b=a; int q=[b::]v;",
        "namespace a {struct I{};} struct C: [a::]I{};",
        "namespace a {struct I{static int k;};} int g(){return [a::]I::k;}",
        "void run(int); namespace n {void run(int,int); void g(){[]run(1);}}",
    ] {
        confirm(program);
    }
}

#[test]
fn a_written_operator_name_is_a_function() {
    let src =
        "namespace n { struct S {}; int operator+(S,S); } int g(n::S s){return n::operator+(s,s);}";
    parse(src, |fe| {
        let q = SpellingSession::new(fe).unwrap();
        let (id, site) = at(fe, src.rfind("operator").unwrap());
        let wanted = fe.ast.written_refs.get(id).entity.unwrap();
        let list = q.spellings_at(&site, wanted).unwrap();
        assert_eq!(list.site.row, Some(id));
        assert_eq!(
            report(&list, fe),
            "Expr Call Agrees 1 | n::_* Binds LookupSetOnly Direct Same No | ::n::_ Binds LookupSetOnly Direct Same No"
        );
    });
}

#[test]
fn adl_does_not_add_to_the_replay() {
    let src = "namespace n {struct A{}; int run(A);} int g(n::A a){return run(a);}";
    parse(src, |fe| {
        let q = SpellingSession::new(fe).unwrap();
        let (id, site) = at(fe, src.rfind("run").unwrap());
        assert_eq!(fe.ast.written_refs.get(id).how, kiln_ast::written_refs::RefLookup::Adl);
        let list = q.spellings_at(&site, named(fe, "run")).unwrap();
        assert_eq!(list.site.row, Some(id));
        assert_eq!(
            report(&list, fe),
            "Expr Call Skipped(FoundByAdl) 0 | n::_ Binds LookupSetOnly Direct Ends No | ::n::_ Binds LookupSetOnly Direct Ends No"
        );
    });
}

#[test]
fn an_unusable_session_and_an_absent_row() {
    let dir = scratch::scratch("spell-empty");
    let file = dir.join("unit.cpp");
    std::fs::write(&file, "int v;").unwrap();
    let args = ["-std=c++20", "-fsyntax-only", file.to_str().unwrap()].map(str::to_owned);
    run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
        assert_eq!(SpellingSession::new(fe).unwrap_err().word(), "UnitNotUsable");
    })
    .unwrap()
    .value
    .unwrap();
    parse("int v;", |fe| {
        let q = SpellingSession::new(fe).unwrap();
        let site = Site { range: kiln_source::Span::INVALID, role: None };
        assert_eq!(q.spellings_at(&site, named(fe, "v")).unwrap_err().word(), "NoSuchSite");
    });
}

#[test]
fn the_leader_range_and_the_asked_role() {
    use kiln_ast::written_refs::RefRole;
    let src = "namespace a { struct I { static int k; }; } int x=a::I::k;";
    parse(src, |fe| {
        let q = SpellingSession::new(fe).unwrap();
        let (_, terminal) = at(fe, src.rfind('k').unwrap());
        let (_, component) = at(fe, src.rfind("a::").unwrap());
        let (_, leader) = at(fe, src.rfind("I::").unwrap());
        let k = named(fe, "k");
        for site in [terminal, component] {
            assert_eq!(
                q.spellings_at(&site, k),
                Err(SpellingRefusal::NotLeader { leader: leader.range })
            );
        }
        let wrong_role = Site { role: Some(RefRole::Type), ..terminal };
        assert_eq!(q.spellings_at(&wrong_role, k).unwrap_err().word(), "NoSuchSite");
    });
}

#[test]
fn a_nested_argument_uses_the_invocations_scope() {
    // The macro definitions are outside the scope in which the
    // using-directive makes the bare name visible.
    check(
        "#define INNER(x) x\n#define OUTER(x) INNER(x)\nnamespace n {int v;} namespace b {using namespace n; int q=OUTER(@v);}",
        "Expr Plain Agrees 0 arg | _* Binds Entity UsingDirective Same NotChecked | n::_ Undecided(LocalScope) Entity Direct Same NotChecked | ::n::_ Binds Entity Direct Same NotChecked",
    );
}

#[test]
fn a_matching_identifier_does_not_make_a_type_a_value_or_a_value_a_type() {
    check("namespace a {struct v{};} namespace b { int v; int q=@v;}", "NotDenoted");
    check("namespace a {int v;} namespace b { struct v{}; @v q;}", "NotDenoted");
    check("struct S {static int v;}; int v; int q=@v;", "Later/ClassMember");
}

#[test]
fn parameters_and_enumerators_can_hide_a_bare_name() {
    for program in [
        "long v; using F = void(int v, decltype(::@v));",
        "long v; typedef void F(int v, decltype(::@v));",
        "long v; void (*fp)(int v, decltype(::@v) w);",
        "long v; void g(int (&r)(int v, decltype(::@v)));",
        "long v; template<class> struct F {}; F<void(int v, decltype(::@v))> x;",
        "long v; auto p = static_cast<void(*)(int v, decltype(::@v))>(nullptr);",
        "long v; using F = auto(int v) -> decltype(::@v);",
        "long v; template<class T> concept C = requires(int v) { sizeof(::@v); };",
        "constexpr int v = 5; struct S { enum class E : int { v = 1, w = ::@v }; };",
        "constexpr int v = 5; enum class E { v = 1, w = ::@v };",
        "constexpr int v = 5; void g(){ enum E { v = 1, w = ::@v }; }",
        "long v; int f(){return sizeof(static_cast<void(*)(int v, decltype(::@v))>(nullptr));}",
        "long v; void f(int v, decltype(::@v));",
        "long v; auto f = [](int v, decltype(::@v)){};",
        "long v; auto f = [v=0](){return ::@v;};",
        "long v; struct S { using F = void(int v, decltype(::@v)); };",
        "long v; static_assert(requires(int v){sizeof(::@v);});",
        "long v; template <typename T> requires requires(int v) {sizeof(::@v);} void f();",
    ] {
        check(
            program,
            "Expr Plain Agrees ::0 | _ Undecided(LocalScope) Entity Direct Same No | ::_* Binds Entity Direct Same No",
        );
    }
    check(
        "namespace a { constexpr int v = 1; } using namespace a; enum class E { v = 2, w = a::@v }; static_assert(int(E::w) == 1);",
        "Expr Plain Agrees 1 | _ Undecided(LocalScope) Entity Direct Same No | a::_* Binds Entity Direct Same No | ::a::_ Binds Entity Direct Same No",
    );
}

#[test]
fn the_search_includes_template_heads_and_declarations_in_other_scopes() {
    for program in [
        "long v; template<class v, class U = decltype(::@v)> struct S;",
        "long v; template<template<class v, class U = decltype(::@v)> class T> struct S;",
        "long v; template<class v> requires (sizeof(::@v)>0) struct S;",
        "long v;\n#define V int v;\nvoid g(){V (void)::@v;}",
        "long v; void f(){if(int v=1;v)(void)::@v;}",
        "long v; void f(){int a[1]{}; auto [v] = a; (void)::@v;}",
        "long v; void f(){try{}catch(int v){(void)::@v;}}",
        "long v; void f(){for(int v: \"a\")(void)::@v;}",
    ] {
        check(
            program,
            "Expr Plain Agrees ::0 | _ Undecided(LocalScope) Entity Direct Same No | ::_* Binds Entity Direct Same No",
        );
    }
    check(
        "namespace a {int v;} void g(){typedef int a; struct L {void m(){(void)::a::@v;}};}",
        "Expr Plain Agrees ::1 | a::_ Undecided(LocalScope) Entity Direct Same No | ::a::_* Binds Entity Direct Same No",
    );
}

#[test]
fn an_unshadowed_name_survives_write_back() {
    for program in [
        "long v; using F = void(int i, decltype(::@v));",
        "long v; template<class T> concept C = requires(int i) { sizeof(::@v); };",
        "constexpr int v = 5; enum class E { i = 1, w = ::@v };",
    ] {
        check(
            program,
            "Expr Plain Agrees ::0 | _ Binds Entity Direct Same No | ::_* Binds Entity Direct Same No",
        );
        confirm(&program.replace("::@", "[::]"));
    }
}

const V_MAY_BE_HIDDEN: &str = "Expr Plain Agrees ::0 | _ Undecided(LocalScope) Entity Direct Same No | ::_* Binds Entity Direct Same No";
const V_BINDS: &str =
    "Expr Plain Agrees ::0 | _ Binds Entity Direct Same No | ::_* Binds Entity Direct Same No";

#[test]
fn a_local_friend_sees_the_parameter_or_enumerator_outside_the_lambda() {
    // The function f has the namespace as its semantic context. Dropping
    // the root in its parameter type would change the operand of sizeof.
    let call = "[] { void f(int (&)[1]); struct L { friend void f(int (&)[sizeof(::@v) > 0]); }; return 0; }()";
    for program in [
        "long v; void g(char v, int w = CALL);",
        "long v; auto fn = [](char v, int w = CALL) {};",
        "long v; struct C { void g(char v, int w = CALL); };",
        "long v; void g(char v) noexcept(CALL);",
        "long v; auto g(char v) -> decltype(CALL);",
        "constexpr long v = 5; enum class E { v = 1, w = CALL };",
    ] {
        check(&program.replace("CALL", call), V_MAY_BE_HIDDEN);
    }
    check(
        &format!("struct I {{ long l; }}; void g(int I, int w = {});", call.replace("@v", "@I")),
        "Type Plain Agrees ::0 | _ Undecided(LocalScope) Entity Direct Same No | ::_* Binds Entity Direct Same No",
    );
}

#[test]
fn local_declarations_do_not_cut_off_the_enclosing_function() {
    for program in [
        "long v; void g(char v) { void f(int (&)[1]); struct L { friend void f(int (&)[sizeof(::@v) > 0]); }; }",
        "long v; template<unsigned long> class Box; void g(char v) { struct L { friend class Box<sizeof(::@v)>; }; }",
        "long v; template<unsigned long> class Box; void g(char v, int w = [] { struct L { friend class Box<sizeof(::@v)>; }; return 0; }());",
        "long v; void g(char v) { void f(int (&)[sizeof(::@v) > 0]); }",
        "long v; void g(char v) { extern int x[sizeof(::@v)]; }",
        "long v; void g(char v) { struct L { void m(){ (void)::@v; } }; }",
        "long v; void g(char v) { struct L { struct In { int x[sizeof(::@v)]; }; }; }",
        "long v; void g(char v) { struct L { struct In; }; struct L::In { int x[sizeof(::@v)]; }; }",
        "long v; void g(char v) { struct L { void m() { struct In { void f() { (void)::@v; } }; } }; }",
        "long v; void g(char v) { [] { (void)sizeof(::@v); }(); }",
        "long v; void g(char v) { typedef int A[sizeof(::@v)]; }",
        "long v; void g(char v) { int a[] = {1, 2}; auto [x, y] = (sizeof(::@v), a); }",
    ] {
        check(program, V_MAY_BE_HIDDEN);
    }
}

#[test]
fn a_hider_in_an_out_of_line_definition_still_counts() {
    for program in [
        "long v; struct S { void f(char v); }; void S::f(char v) { (void)::@v; }",
        "long v; namespace n { void f(char v); } void n::f(char v) { (void)::@v; }",
        "long v; struct S { static long x; }; long S::x = [](int v) { return ::@v; }(0);",
        "long v; namespace n { enum class E; } enum class n::E { v = 0, a = sizeof(::@v) };",
    ] {
        check(program, V_MAY_BE_HIDDEN);
    }
}

#[test]
fn qualified_definitions_and_instantiations_use_the_written_member() {
    for program in [
        "long v; struct S { void f(); }; void S::f() { (void)::@v; }",
        "long v; struct S { S(); }; S::S() { (void)::@v; }",
        "long v; struct S { static int x; }; int S::x = ::@v;",
        "long v; namespace n { void f(); } void n::f() { (void)::@v; }",
        "long v; namespace n { extern int x; } int n::x = ::@v;",
        "long v; namespace n { struct S; } struct n::S { int q = ::@v; };",
        "long v; inline namespace i { namespace n {} } namespace n { int f() { return ::@v; } }",
        "long v; template<class T> struct S { static long x; }; template<class T> long S<T>::x = ::@v; long y = S<int>::x;",
        "long v; template<class T> struct S { void f(); }; template<class T> void S<T>::f() { (void)::@v; }",
        "long v; namespace n { template<class> int f(); } template<> int n::f<int>() { return ::@v; }",
        "long v; namespace n { template<class> struct S; } template<> struct n::S<int> { int q = ::@v; };",
        "long v; namespace n { template<class> int i; } template<> int n::i<int> = ::@v;",
        "long v; namespace n { template<class> struct S; } template<class T> struct n::S<T*> { int q = ::@v; };",
        "long v; namespace n { template<class> int t; } template<class T> int n::t<T*> = ::@v;",
        "long v; namespace n { template<int> struct S {}; } template struct n::S<sizeof(::@v)>;",
        "long v; namespace n { template<int> int x; } template int n::x<sizeof(::@v)>;",
        "long v; namespace n { template<int> void f() {} } template void n::f<sizeof(::@v)>();",
        "long v; template<class> struct S { S(int); }; S(decltype(::@v)) -> S<int>;",
    ] {
        check(program, V_BINDS);
        confirm(&program.replace("::@", "[::]"));
    }
}

#[test]
fn friends_of_a_namespace_scope_class_keep_their_spelling_lists() {
    // Replay of the bare name in this friend template head was already
    // inconclusive. The written rooted name still binds.
    check("long v; struct S { template<decltype(::@v)> friend class Box; };", V_MAY_BE_HIDDEN);
    for program in [
        "long v; struct S { friend int f() { return ::@v; } };",
        "long v; struct S { template<class T> friend int f(T) { return ::@v; } };",
        "long v; namespace n { template<long> class Box; } struct S { template<decltype(::@v)> friend class n::Box; };",
        "long v; namespace n { template<int> class Box; } struct S { friend class n::Box<sizeof(::@v)>; };",
        "long v; struct S { template<class T> friend void f(T, decltype(::@v)); };",
    ] {
        check(program, V_BINDS);
        confirm(&program.replace("::@", "[::]"));
    }
}

/// Known limit: the candidate should be Undecided/LocalScope. Replay can
/// miss S between the friend's namespace and the member as written.
/// Pin both the report and the different entity found by a fresh parse.
#[test]
fn known_limit_friend_replay_misses_the_enclosing_class() {
    // ^ marks the root to remove. @ marks the terminal in both parses.
    for (program, expected, rebound) in [
        (
            "long v; struct S { static char v; struct In; }; struct S::In { friend void f(int (&)[sizeof(^::@v) > 0]); };",
            V_BINDS,
            "S::v",
        ),
        (
            "long v; struct S { static char v; void f(); }; void S::f() { void g(int (&)[1]); struct L { friend void g(int (&)[sizeof(^::@v) > 0]); }; }",
            V_BINDS,
            "S::v",
        ),
        (
            "struct I {}; struct S { using I = int; struct In; }; struct S::In { friend void f(^::@I*); };",
            "Type Plain Agrees ::0 | _ Binds Entity Direct Same No | ::_* Binds Entity Direct Same No",
            "S::I",
        ),
        (
            "namespace a { long v; } struct S { struct a { static char v; }; struct In; }; struct S::In { friend void f(int (&)[sizeof(^::a::@v)]); };",
            "Expr Plain Agrees ::1 | a::_ Binds Entity Direct Same No | ::a::_* Binds Entity Direct Same No",
            "S::a::v",
        ),
    ] {
        check(&program.replace('^', ""), expected);
        let edited = program.replace("^::", "");
        let offset = edited.find('@').unwrap();
        parse(&edited.replace('@', ""), |fe| {
            let (id, _) = at(fe, offset);
            let row = fe.ast.written_refs.get(id);
            assert_eq!(row.flags & kiln_ast::written_refs::REF_UNRESOLVED, 0, "{edited}");
            let mut entity = fe.ast.strip_shadow(row.entity.unwrap());
            for component in rebound.rsplit("::") {
                let decl = fe.ast.decls.get(entity);
                assert_eq!(
                    decl.name().as_ident().unwrap().as_str(fe.ast.symbols()),
                    component,
                    "{edited}"
                );
                entity = decl.ctx().unwrap();
            }
            assert_eq!(entity, fe.ast.tu, "{edited}");
        });
    }
}

#[test]
fn a_linkage_specification_is_transparent_at_every_depth() {
    for program in [
        r#"extern "C" { int v; int get(void) { return ::@v; } }"#,
        r#"long v; extern "C++" { void g(int v); int q = sizeof(::@v); }"#,
        r#"extern "C" { extern "C++" { int v; int get(void) { return ::@v; } } }"#,
        r#"long v; extern "C" int get(void); extern "C" int get(void) { return ::@v; }"#,
        r#"long v; extern "C" auto get(void) -> decltype(::@v);"#,
        r#"long v; namespace n { extern "C" { void g(int v); int get(void) { return ::@v; } } }"#,
    ] {
        check(program, V_BINDS);
        confirm(&program.replace("::@", "[::]"));
    }
    check(r#"extern "C" { int v; int get(int v) { return ::@v; } }"#, V_MAY_BE_HIDDEN);
}

#[test]
fn a_block_using_declaration_keeps_the_scope_of_the_enumerator() {
    let src = "enum class E { a, b }; int f() { using enum E; return (int)b; }";
    parse(src, |fe| {
        let q = SpellingSession::new(fe).unwrap();
        let (_, site) = at(fe, src.rfind('b').unwrap());
        assert_eq!(q.spellings_at(&site, named(fe, "a")).unwrap_err().word(), "NotDenoted");
    });
    for program in [
        "namespace m { enum class E { a, b }; } int f(m::E e) { switch (e) { using enum m::E; case @a: return 1; default: return 0; } }",
        "namespace m { enum class E { a }; } void f() { using enum m::E; int q = (int)@a; }",
        "namespace m { enum class E { a }; } void f() { [] { using enum m::E; int q = (int)@a; }(); }",
        "namespace m { enum class E { a }; } void f() { using m::E::a; int q = (int)@a; }",
    ] {
        check(program, "Later/ScopedEnumerator");
    }
    check(
        "struct C { enum class E { a }; }; void f() { using enum C::E; int q = (int)@a; }",
        "Later/ClassMember",
    );
    check(
        "struct C { enum E { a }; }; void f() { using enum C::E; int q = (int)@a; }",
        "Later/ClassMember",
    );
}

#[test]
fn other_namespace_members_imported_in_a_block_still_have_candidates() {
    check(
        "namespace m { struct I {}; } void f() { using m::I; @I x; }",
        "Type Plain Blocked 0 | _* Undecided(LocalScope) Entity Direct Same No | m::_ Binds Entity Direct Same No | ::m::_ Binds Entity Direct Same No",
    );
    check(
        "namespace m { void g(); } void f() { using m::g; @g(); }",
        "Expr Call Blocked 0 | _* Undecided(LocalScope) LookupSetOnly Direct Same No | m::_ Binds LookupSetOnly Direct Ends No | ::m::_ Binds LookupSetOnly Direct Ends No",
    );
    check(
        "namespace m { int x; } int f() { using m::x; return @x; }",
        "Expr Plain Blocked 0 | _* Undecided(LocalScope) Entity Direct Same No | m::_ Binds Entity Direct Same No | ::m::_ Binds Entity Direct Same No",
    );
}

#[test]
fn a_replacement_list_can_open_a_scope_around_an_argument() {
    check(
        "namespace a { int v; } using namespace a;\n#define CHECK(x) do { int v = 0; (void)(x); } while (0)\nvoid g() { CHECK(a::@v); }",
        "Expr Plain Agrees 1 arg | _ Undecided(LocalScope) Entity Direct Same NotChecked | a::_* Binds Entity Direct Same NotChecked | ::a::_ Binds Entity Direct Same NotChecked",
    );
    check(
        "int v;\n#define IN(x) namespace z { int v; int q = x; }\nIN(::@v)",
        "Expr Plain Agrees ::0 arg | _ Undecided(LocalScope) Entity Direct Same NotChecked | ::_* Binds Entity Direct Same NotChecked",
    );
    check(
        "int v;\n#define WITH(x) [](int v) { return x; }\nauto f = WITH(::@v);",
        "Expr Plain Agrees ::0 arg | _ Undecided(LocalScope) Entity Direct Same NotChecked | ::_* Binds Entity Direct Same NotChecked",
    );
    check(
        "namespace a {struct I{};} using namespace a;\n#define IN(x) namespace z { struct I{}; x obj; }\nIN(a::@I)",
        "Type Plain Agrees 1 arg | _ Undecided(LocalScope) Entity Direct Same NotChecked | a::_* Binds Entity Direct Same NotChecked | ::a::_ Binds Entity Direct Same NotChecked",
    );
    check(
        "namespace a {void run(int);} using namespace a;\n#define IN(x) namespace z { void run(char*); void g(){ x(1); } }\nIN(a::@run)",
        "Expr Call Agrees 1 arg | _ Undecided(LocalScope) LookupSetOnly Direct Starts NotChecked | a::_* Binds LookupSetOnly Direct Same NotChecked | ::a::_ Binds LookupSetOnly Direct Same NotChecked",
    );
}

#[test]
fn an_injected_template_name_is_kept_as_written() {
    use kiln_ast::written_refs::RefLookup;
    for (program, role) in [
        ("namespace n { template<class T> struct Box { @Box *next; }; }", "Type"),
        ("namespace n { template<class T> struct Box { Box(const @Box&); }; }", "Type"),
        ("namespace n { template<class T> struct Box { Box &operator=(@Box const&); }; }", "Type"),
        ("namespace n { template<class T> struct Box { @Box *next(); }; }", "Type"),
        ("namespace n { template<class T> struct Box { friend void f(@Box); }; }", "Type"),
        (
            "namespace n { template<class> struct B {}; template<class T> struct Box : B<@Box> {}; }",
            "Type",
        ),
        (
            "namespace n { template<class T> struct Box { static int k; int g(){return @Box::k;} }; }",
            "Nns",
        ),
        (
            "namespace n { template<class T> struct Box { using V=int; typename @Box::V v; }; }",
            "Nns",
        ),
        ("template<class T> struct Box { @Box *p; };", "Type"),
        (
            "namespace n { template<class> struct Box; template<class T> struct Box<T*> { @Box *p; }; }",
            "Type",
        ),
        (
            "namespace n { template<class> struct Box; template<> struct Box<int> { @Box *p; }; }",
            "Type",
        ),
    ] {
        let source = program.replace('@', "");
        parse(&source, |fe| {
            let q = SpellingSession::new(fe).unwrap();
            let (id, site) = at(fe, program.find('@').unwrap());
            let row = fe.ast.written_refs.get(id);
            assert_eq!(row.how, RefLookup::Injected);
            // Ask separately for the injected record (which can be a
            // specialization), the primary record, and the template itself.
            let primary = named(fe, "Box");
            for wanted in
                [row.entity.unwrap(), primary, fe.ast.described_template(primary).unwrap()]
            {
                let list = q.spellings_at(&site, wanted).unwrap();
                assert_eq!(list.site.row, Some(id));
                assert_eq!(
                    report(&list, fe),
                    format!(
                        "{role} Plain Blocked 0 | _* Undecided(LocalScope) Entity Direct Same No"
                    ),
                    "{program}"
                );
            }
        });
    }
    check(
        "namespace n { struct Box { @Box *p; }; }",
        "Type Plain Agrees 0 | _* Binds Entity Direct Same No | n::_ Binds Entity Direct Same No | ::n::_ Binds Entity Direct Same No",
    );
}

#[test]
fn the_leader_after_a_member_operator_uses_the_objects_class() {
    for program in [
        "struct B { int k; }; namespace n { struct B { int k; }; } struct D : n::B { }; int g(D d) { return d.n::@B::k; }",
        "namespace n { struct I { int k; }; } struct J : n::I { struct n { struct I { int k; }; }; }; int f(J j) { return j.::n::@I::k; }",
        "namespace n { struct I { int k; }; } struct J : n::I { using n = int; }; int f(J *p) { return p->::n::@I::k; }",
        "namespace n { struct I { int k; }; } struct J : n::I {};\n#define AR ->\nint f(J *p) { return p AR n::@I::k; }",
        "namespace n {template<class> struct B{int k;};} struct D : n::B<int>{}; int f(D d){return d.template @B<int>::k;}",
        "namespace n {template<class> struct B{int k;};} struct D : n::B<int>{}; int f(D *d){return d->template @B<int>::k;}",
    ] {
        check(program, "MemberAccess");
    }
    // No leader row survives at B with a namespace after template.
    for program in [
        "namespace n {template<class> struct B{int k;};} struct D : n::B<int>{}; int f(D d){return d.template n::@B<int>::k;}",
        "namespace n {template<class> struct B{int k;};} struct D : n::B<int>{}; int f(D *p){return p->template n::@B<int>::k;}",
    ] {
        let offset = program.find('@').unwrap();
        parse(&program.replace('@', ""), |fe| {
            assert!(!fe.ast.written_refs.iter().any(|(_, r)| {
                fe.sm.offset_of(r.range.lo).is_some_and(|(_, i)| i as usize == offset)
            }));
        });
    }
}

#[test]
fn elaborated_tags_ignore_values_but_not_a_nearer_typedef() {
    check(
        "struct stat { int m; }; int stat(const char*); void g() { struct @stat st; }",
        "Type Plain Agrees 0 | _* Binds Entity Direct Same No | ::_ Binds Entity Direct Same No",
    );
    check(
        "namespace n { struct stat { int m; }; int stat(const char*); } struct n::@stat st;",
        "Type Plain Agrees 1 | n::_* Binds Entity Direct Same No | ::n::_ Binds Entity Direct Same No",
    );
    check(
        "namespace a { union U { int m; }; int U; } union a::@U u;",
        "Type Plain Agrees 1 | a::_* Binds Entity Direct Same No | ::a::_ Binds Entity Direct Same No",
    );
    check(
        "namespace n { enum E{a}; int E; } enum n::@E e;",
        "Type Plain Agrees 1 | n::_* Binds Entity Direct Same No | ::n::_ Binds Entity Direct Same No",
    );
    check(
        "namespace n {class S{};} int S; class n::@S x;",
        "Type Plain Agrees 1 | n::_* Binds Entity Direct Same No | ::n::_ Binds Entity Direct Same No",
    );
    check(
        "struct S{}; namespace a {using S=int; struct ::@S x; }",
        "Type Plain Agrees ::0 | ::_* Binds Entity Direct Same No",
    );
    check(
        "struct S{}; int S; struct [[maybe_unused]] @S x;",
        "Type Plain Agrees 0 | _* Binds Entity Direct Same No | ::_ Binds Entity Direct Same Yes",
    );
    check(
        "struct S{}; int S; struct alignas(16) @S x;",
        "Type Plain Agrees 0 | _* Binds Entity Direct Same No | ::_ Binds Entity Direct Same Yes",
    );
    check(
        "namespace a {struct S{};int S;} struct [[maybe_unused]] a::@S x;",
        "Type Plain Agrees 1 | a::_* Binds Entity Direct Same No | ::a::_ Binds Entity Direct Same Yes",
    );
    check(
        "namespace a {struct S{};} struct alignas(16) a::@S x;",
        "Type Plain Agrees 1 | a::_* Binds Entity Direct Same No | ::a::_ Binds Entity Direct Same Yes",
    );
}

#[test]
fn the_refusal_names_the_scope() {
    check("void g(){struct L{}; @L x;}", "Unnameable/Local");
    check("void g(){typedef int I; @I x=1;}", "Unnameable/Local");
    check("void g(){enum {kk}; int q=@kk;}", "Unnameable/Local");
    check("void g(){void run(); @run();}", "Unnameable/Local");
    check(
        "namespace m { enum class E { a }; } namespace n { using enum m::E; } int q = (int)n::@a;",
        "Later/ScopedEnumerator",
    );
    check("template<class T> struct S{ @T v; };", "Unnameable/TemplateParameter");
    check("template<int N> int q=@N;", "Unnameable/TemplateParameter");
}

#[test]
fn the_expression_excludes_a_namespace_and_recovery_keeps_the_call() {
    check("namespace a { namespace v {} } namespace b { int v; int q = @v; }", "NotDenoted");
    check(
        "namespace a{int v;} void g(){@v(1);}",
        "Expr Call Skipped(Unresolved) 0 errors | a::_ Binds LookupSetOnly Direct Ends No | ::a::_ Binds LookupSetOnly Direct Ends No",
    );
}

#[test]
fn a_written_root_needs_no_glue_check_and_a_qualified_directive_is_indirect() {
    check(
        "namespace a { struct I{}; } template<class T> ::a::@I f();",
        "Type Plain Agrees ::1 | a::_ Binds Entity Direct Same No | ::a::_* Binds Entity Direct Same No",
    );
    check(
        "namespace a { int v; namespace b { using namespace a; } } int q = a::b::@v;",
        "Expr Plain Agrees 2 | a::b::_* Binds Entity UsingDirective Same No | a::_ Binds Entity Direct Same No | ::a::_ Binds Entity Direct Same No",
    );
}

#[test]
fn lookup_in_two_scopes_and_in_a_set_of_aliases() {
    check(
        "namespace a {struct X{};void f(X);} struct X{}; struct S{friend void a::f(@X);};",
        "Type Plain Blocked 0 | _* Undecided(View) Entity Direct Same No | a::_ Binds Entity Direct Same No | ::a::_ Binds Entity Direct Same No",
    );
    check(
        "namespace a{using I=int;} namespace b{using I=int;} using namespace a; using namespace b; a::@I v;",
        "Type Plain Agrees 1 | a::_* Binds Entity Direct Same No | ::a::_ Binds Entity Direct Same No",
    );
    check(
        "namespace a{struct I{};} namespace b{using I=a::I;} using namespace a; using namespace b; a::@I v;",
        "Type Plain Agrees 1 | a::_* Binds Entity Direct Same No | ::a::_ Binds Entity Direct Same No",
    );
}

#[test]
fn the_row_can_mark_a_dependent_member_or_a_would_be_dependent_name() {
    check("struct A{ int k; }; template<class T> int f(T a){return a.@k;}", "MemberAccess");
    check(
        "template<class T> struct X{static int v; int g(){return @v;}}; int f(){return X<int>().g();}",
        "Dependent",
    );
}

#[test]
fn a_later_declaration_makes_the_friend_visible_only_later() {
    check(
        "namespace n{ struct X{friend void f(X);}; } void g(n::X x){@f(x);} namespace n{ void f(X); }",
        "NoCandidate",
    );
}

#[test]
fn builtin_templates_and_variable_template_expressions() {
    check(
        "template<class T,T...> struct pack{}; using A=@__make_integer_seq<pack,int,4>;",
        "Template Plain Blocked 0 | _* Undecided(LocalScope) Entity Direct Same No | ::_ Undecided(View) Entity Direct Same No",
    );
    check(
        "namespace n {template<class T> int v=1;} int w=n::@v<int>;",
        "Expr Plain Agrees 1 | n::_* Binds Entity Direct Same No | ::n::_ Binds Entity Direct Same No",
    );
}

#[test]
fn a_value_template_does_not_supply_a_type() {
    for program in [
        "namespace a{template<class T>int v=0;} namespace b{template<class>struct v{}; @v<int> x;}",
        "namespace n {template<class> void v();} namespace b{template<class>struct v{}; @v<int> x;}",
    ] {
        parse(&program.replace('@', ""), |fe| {
            let q = SpellingSession::new(fe).unwrap();
            let (_, site) = at(fe, program.find('@').unwrap());
            let refusal = q.spellings_at(&site, named(fe, "v")).unwrap_err();
            assert_eq!(refusal.word(), "NoCandidate");
            let SpellingRefusal::NoCandidate { disproofs } = refusal else { unreachable!() };
            assert_eq!(disproofs.len(), 3);
            assert!(disproofs.iter().all(|(_, d)| *d == Disproof::WrongKind));
        });
    }
}

#[test]
fn an_unnamed_declaration_and_a_conversion_function() {
    let src = "struct {int x;} obj; int v; int q=v;";
    parse(src, |fe| {
        let q = SpellingSession::new(fe).unwrap();
        let (_, site) = at(fe, src.rfind('v').unwrap());
        let d = fe.ast.decls.get(named(fe, "x")).ctx().unwrap();
        assert_eq!(q.spellings_at(&site, d).unwrap_err().word(), "Unnameable/Unnamed");
    });
    let src = "struct A {operator int();}; A::operator int(){return 0;}";
    parse(src, |fe| {
        let q = SpellingSession::new(fe).unwrap();
        let (_, site) = at(fe, src.rfind("operator").unwrap());
        assert_eq!(q.spellings_at(&site, named(fe, "A")).unwrap_err().word(), "SpecialName");
    });
}

#[test]
fn a_destructor_and_its_type_share_a_range() {
    use kiln_ast::written_refs::RefRole;
    let src = "struct I{}; void f(I* p){p->~I();}";
    parse(src, |fe| {
        let q = SpellingSession::new(fe).unwrap();
        let (_, site) = at(fe, src.rfind('I').unwrap());
        for (role, word) in [
            (None, "NoSuchSite"),
            (Some(RefRole::Type), "SpecialName"),
            (Some(RefRole::Member), "SpecialName"),
        ] {
            assert_eq!(
                q.spellings_at(&Site { role, ..site }, named(fe, "I")).unwrap_err().word(),
                word
            );
        }
    });
}

#[test]
fn a_declined_layout_is_unusable_with_the_other_tables_on() {
    let dir = scratch::scratch("spell-layout");
    let file = dir.join("unit.cpp");
    std::fs::write(&file, "int v; int x=v;").unwrap();
    let mut opts = spelling_options();
    opts.ns_layout = false;
    let args = ["-std=c++20", "-fsyntax-only", file.to_str().unwrap()].map(str::to_owned);
    run_front_end("kiln++", &args, opts, |fe| {
        assert!(fe.ast.written_refs.ns_layout_declined());
        assert_eq!(SpellingSession::new(fe).unwrap_err().word(), "UnitNotUsable");
    })
    .unwrap()
    .value
    .unwrap();
}

#[test]
fn importing_a_module_makes_the_session_unusable() {
    let dir = scratch::scratch("spell-import");
    let file = dir.join("unit.cpp");
    std::fs::write(dir.join("m.cppm"), "export module m;\nexport int one(){return 1;}\n").unwrap();
    std::fs::write(&file, "import m;\nint f(){return one();}\n").unwrap();
    let path = format!("-fprebuilt-module-path={}", dir.display());
    let args = ["-std=c++20", "-fsyntax-only", &path, file.to_str().unwrap()].map(str::to_owned);
    run_front_end("kiln++", &args, spelling_options(), |fe| {
        assert!(fe.ast.modules.units.iter().any(|u| !u.imports.is_empty()));
        assert!(!fe.ast.written_refs.ns_layout_declined());
        assert_eq!(SpellingSession::new(fe).unwrap_err().word(), "UnitNotUsable");
    })
    .unwrap()
    .value
    .unwrap();
}

#[test]
fn a_cut_short_unit_cannot_answer() {
    use kiln_driver::front_end::UnitEnd;
    use kiln_source::Overlay;
    let dir = scratch::scratch("spell-cut");
    let file = dir.join("unit.cpp");
    let header = dir.join("gone.h");
    std::fs::write(&header, "").unwrap();
    std::fs::write(&file, "#if __has_include(\"gone.h\")\n#endif\nint f(){return 1;}\n").unwrap();
    let mut overlay = Overlay::new();
    overlay.replace_with(&header, Box::new(|| Err(std::io::Error::other("gone")))).unwrap();
    let mut opts = spelling_options();
    opts.call_on_cut_short = true;
    opts.overlay = Some(std::sync::Arc::new(overlay));
    let args = ["-std=c++20", "-fsyntax-only", file.to_str().unwrap()].map(str::to_owned);
    run_front_end("kiln++", &args, opts, |fe| {
        assert!(matches!(fe.unit_end, UnitEnd::CutShort(_)));
        assert_eq!(SpellingSession::new(fe).unwrap_err().word(), "UnitNotUsable");
    })
    .unwrap()
    .value
    .unwrap();
}
