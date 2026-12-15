//! WP-5369. The retained stub and both nominations have their own lookup points.
use super::*;
use kiln_ast::ns_lookup::SplitSegment;
use kiln_driver::{
    OpeningWrapSegment, SplitDirectiveId, SplitDirectivePair, SplitGuardedImport, SplitSide,
    respell_admissible,
};

const MOVED: &str = "namespace legacy { namespace sys { int moved(){return 7;} } }\n";
const IMPORT: &str = "using namespace legacy;\nusing namespace sys;\n";
const HELD: &str = "namespace legacy { int held(){return 1;} }\n";
const MAIN: &str = "int main(){return moved()+held()-8;}\n";
const ID: u64 = 5369;

#[derive(Clone, Copy, Debug)]
enum Guard {
    AtRoot,
    Late,
    Missing,
}

fn check(source: &str, guard: Guard, expected: Result<(), RequalReason>) {
    for compat in ["19", "22"] {
        let files = Sources::new("", source);
        files.check_with_args(compat, &["-std=c++20"], |fe| {
            let ast = fe.ast;
            let at = |i| fe.sm.loc(fe.main_file.unwrap(), u32::try_from(i).unwrap());
            let refs = &ast.written_refs;
            let directive = |name: &str| {
                let start = source.rfind(&format!("using namespace {name};")).unwrap();
                refs.iter()
                    .find(|(_, r)| {
                        r.role == RefRole::UsingDirective
                            && r.range.lo == at(start + "using namespace ".len())
                    })
                    .unwrap()
                    .1
                    .enclosing
                    .unwrap()
            };
            let root = opening(fe, "main.cpp", "legacy");
            let legacy = [ast.symbols().intern("legacy")];
            let acme = [ast.symbols().intern("acme")];
            let import_at = at(source.find(IMPORT).unwrap());
            let pair = SplitDirectivePair {
                retained_directive: directive("legacy"),
                retained: &legacy,
                guard: match guard {
                    Guard::Missing => None,
                    site => Some(SplitGuardedImport {
                        at: if matches!(site, Guard::Late) {
                            at(source.find("using namespace sys;").unwrap())
                        } else {
                            import_at
                        },
                        target: &acme,
                        id: ID,
                    }),
                },
            };
            let segment = OpeningWrapSegment {
                opening: root,
                start: None,
                end: None,
                side: SplitSide::Moved,
            };
            let result = RequalSession::with_split_directive_pair(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                (&[root], &[segment]),
                acme[0],
                &[],
                pair,
            );
            let context = format!("compat {compat}, {guard:?}\n{source}");
            if let Err(reason) = expected {
                assert_eq!(result.unwrap_err().reason, reason, "{context}");
                return;
            }
            let session = result.unwrap_or_else(|e| panic!("{context}: {e:?}"));
            assert!(session.unplaced_members().is_empty());
            let lookup = NamespaceLookupAt::with_split_directive_pair(
                ast,
                fe.sm,
                &[SplitSegment { opening: root, start: None, end: None, side: SplitSide::Moved }],
                acme[0],
                &[],
                pair,
            )
            .unwrap();
            let old = NsRef::Real(ast.primary_context(root));
            assert_eq!(lookup.split_directive_nominee(pair.retained_directive), Ok(old));
            let sys = directive("sys");
            let sys_part = lookup.split_directive_nominee(sys).unwrap();
            assert_eq!(lookup.split_directive_renamed(sys), Ok(None));
            assert_eq!(
                lookup.split_directive_respelling(sys, &[ast.symbols().intern("sys")], false),
                Ok(Some(sys_part))
            );
            let moved_sys = source.starts_with(MOVED);
            assert_eq!(matches!(sys_part, NsRef::New(_)), moved_sys);
            assert_members(fe, &session, source, (sys, sys_part), (pair.retained_directive, old));
        });
    }
}

fn assert_members(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    source: &str,
    (sys, sys_part): (DeclId, NsRef),
    (retained, old): (DeclId, NsRef),
) {
    let ast = fe.ast;
    let refs = &ast.written_refs;
    let at = |i| fe.sm.loc(fe.main_file.unwrap(), u32::try_from(i).unwrap());
    let moved_sys = matches!(sys_part, NsRef::New(_));
    for name in ["held", "moved"] {
        let offset = source.rfind(&format!("{name}(")).unwrap();
        let id = refs
            .iter()
            .find_map(|(id, r)| (r.role == RefRole::Expr && r.range.lo == at(offset)).then_some(id))
            .unwrap();
        assert_eq!(respell_admissible(session, id, 0, NsRef::Real(ast.tu), false), Ok(vec![]));
        let answer = session.retained_namespace_lookup(id).unwrap();
        let [binding] = answer.components.as_slice() else { panic!("{answer:?}") };
        let (target, dir) = if (name == "moved") == moved_sys {
            (sys_part, SplitDirectiveId::Written(sys))
        } else if name == "moved" {
            (NsRef::New(0), SplitDirectiveId::Guarded(ID))
        } else {
            (old, SplitDirectiveId::Written(retained))
        };
        assert!(!binding.ambiguous);
        assert_eq!(binding.nominees, [target]);
        assert_eq!(binding.nominations.len(), 1);
        assert_eq!(binding.nominations[0].directive, dir);
        assert_eq!(binding.nominations[0].target, target);
    }
}

/// [namespace.udir], [basic.lookup.unqual]. Reopened names join the import only after declaration.
#[test]
fn late_and_early_retained_openings() {
    check(&format!("{MOVED}{IMPORT}{HELD}{MAIN}"), Guard::AtRoot, Ok(()));
    check(&format!("{MOVED}{HELD}{IMPORT}{MAIN}"), Guard::AtRoot, Ok(()));
}

/// [namespace.udir]. The second directive can also keep a nested nominee in the old root.
#[test]
fn nested_nominee_stays() {
    check(
        &format!(
            "namespace legacy {{int moved(){{return 7;}}}}\nnamespace legacy {{ namespace sys {{ int held(){{return 1;}} }} }}\n{IMPORT}{MAIN}"
        ),
        Guard::AtRoot,
        Ok(()),
    );
}

/// [namespace.def], [namespace.udir]. The retained root needs an opening at the first directive.
#[test]
fn missing_and_late_stubs() {
    let source = format!("{MOVED}{IMPORT}{HELD}{MAIN}");
    check(&source, Guard::Missing, Err(RequalReason::NoEvidence));
    check(&source, Guard::Late, Err(RequalReason::DirectiveNomination));
}

/// [namespace.def.inline]. A non-inline stub cannot establish an inline root.
#[test]
fn inline_root() {
    check(
        &format!("inline {MOVED}{IMPORT}inline {HELD}{MAIN}"),
        Guard::AtRoot,
        Err(RequalReason::UnsupportedForm),
    );
}

/// [namespace.def], [namespace.udir], [namespace.udecl]. Refuse a destination that already
/// exports a competing name or changes a successful overload selection.
#[test]
fn conflicts_between_roots() {
    for prefix in [
        "namespace acme { int held(){return 2;} }\n",
        "namespace other { int held(){return 2;} }\nnamespace acme {using other::held;}\n",
        "namespace acme {namespace sys { int conflict(); }}\n",
    ] {
        check(
            &format!("{prefix}{MOVED}{IMPORT}{HELD}{MAIN}"),
            Guard::AtRoot,
            Err(RequalReason::QualifierUnstable),
        );
    }
    check(
        &format!(
            "namespace acme {{int held(int){{return 8;}}}}\n{MOVED}{IMPORT}namespace legacy {{int held(long){{return 1;}}}}\nint main(){{return moved()+held(0)-8;}}"
        ),
        Guard::AtRoot,
        Err(RequalReason::QualifierUnstable),
    );
}

/// [basic.lookup.qual], [namespace.udir]. Even with a fresh destination, two different
/// projected `sys` namespaces make the untouched subsequent directive ambiguous.
#[test]
fn split_nested_nominee_is_ambiguous() {
    check(
        &format!(
            "{MOVED}namespace legacy {{ namespace sys {{ int held(){{return 1;}} }} }}\n{IMPORT}{MAIN}"
        ),
        Guard::AtRoot,
        Err(RequalReason::DirectiveNomination),
    );
}

/// [namespace.udecl]. A qualified using-declaration still names the
/// retained root. Its target moved, even when no call uses the shadow.
#[test]
fn explicit_using_declaration_loses_the_moved_target() {
    for main in [MAIN, "int main(){return held()-1;}\n"] {
        check(
            &format!("{MOVED}{IMPORT}using legacy::sys::moved;\n{HELD}{main}"),
            Guard::AtRoot,
            Err(RequalReason::QualifierUnstable),
        );
    }
}

/// [basic.scope.pdecl], [namespace.udir]. The first directive also
/// needs an opening. A stub at the second directive cannot supply it.
#[test]
fn an_earlier_import_cannot_see_the_stub() {
    check(
        &format!("{MOVED}using namespace legacy;\n{IMPORT}{HELD}{MAIN}"),
        Guard::AtRoot,
        Err(RequalReason::DirectiveNomination),
    );
}
