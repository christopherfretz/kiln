//! WP-5433: a split directive pair whose retained leg needs its original
//! nominee declared before the directive. Reduced from real code: a
//! refactoring client keeps `using namespace legacy;` in a header's unnamed
//! namespace as a pair when every earlier opening of `legacy` moves and only
//! a later header reopens it for the entities that stay. The pair writes
//! `using namespace ::legacy;` in place, and a retained-nominee stub
//! `namespace legacy {}` at file scope before `namespace {` declares the
//! retained leg's nominee ([namespace.def], [namespace.udir],
//! [basic.lookup.qual], [basic.scope.scope], [namespace.def.general]).
//!
//! Each refusal is asserted on the session (`RequalSession`, which certifies
//! the site in file text first) and on the projection
//! (`NamespaceLookupAt`, which checks the path, the order and the effect on
//! other lookups), so removing a check from either layer fails a test.

use kiln_ast::Ast;
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::ns_lookup::SplitSegment;
use kiln_driver::{
    OpeningWrapSegment, PlacementOptions, SplitDirectivePair, SplitDirectivePairConflict,
    SplitDirectiveRespelling, SplitGuardedImport, SplitOpeningIndependence, SplitRetainedStub,
    SplitRetainedStubRefusal, SplitSegmentRefusal, SplitSide, respell_admissible,
};
use kiln_pp::PpRecord;
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, Loc, SourceManager};

use super::member::clang;
use super::*;

use SplitRetainedStubRefusal as S;

const GUARD_ID: u64 = 0x5433_0001;
const STUB_ID: u64 = 0x5433_0002;

const KB: &str = "namespace legacy { struct APInt { int v; }; constexpr bool operator==(unsigned long, const APInt& a) { return a.v == 1; } }\n";
const KBTEST: &str = "#include \"kb.h\"\nnamespace { using namespace legacy; constexpr bool f(APInt a) { return 1ul == a; } }\n";
const LATE: &str = "namespace legacy { constexpr int stays() { return 2; } }\n";
const USE: &str = "#include \"kbtest.h\"\n#include \"late.h\"\nusing namespace legacy;\nint main() { return f(APInt{1}) && legacy::stays() == 2 ? 0 : 1; }\n";
/// The qualified-only variant: the stayer is reached only as `legacy::stays`.
const USE_QUALIFIED: &str = "#include \"kbtest.h\"\n#include \"late.h\"\nint main() { return f(APInt{1}) && legacy::stays() == 2 ? 0 : 1; }\n";

/// The repro after the split: `kb.h`'s opening renamed in place, and in
/// `kbtest.h` the stub, the guarded stub and import, and the retained leg.
const KB_EDITED: &str = "namespace mason { struct APInt { int v; }; constexpr bool operator==(unsigned long, const APInt& a) { return a.v == 1; } }\n";
const KBTEST_EDITED: &str = "namespace legacy {}\nnamespace mason {}\nusing namespace ::mason;\nnamespace { using namespace ::legacy; constexpr bool f(APInt a) { return 1ul == a; } }\n";

/// The stub, the guard stub and the guarded import go before this token.
const SITE: &str = "namespace {";

/// One translation unit: `main.cpp` and the headers it includes.
#[derive(Clone, Copy)]
struct Repro<'a> {
    kb: &'a str,
    kbtest: &'a str,
    late: &'a str,
    main: &'a str,
}

const REPRO: Repro<'static> = Repro { kb: KB, kbtest: KBTEST, late: LATE, main: USE };

impl<'a> Repro<'a> {
    fn kb(self, kb: &'a str) -> Self {
        Self { kb, ..self }
    }

    fn kbtest(self, kbtest: &'a str) -> Self {
        Self { kbtest, ..self }
    }

    fn late(self, late: &'a str) -> Self {
        Self { late, ..self }
    }

    fn main(self, main: &'a str) -> Self {
        Self { main, ..self }
    }

    fn text(self, file: &str) -> &'a str {
        match file {
            "kb.h" => self.kb,
            "kbtest.h" => self.kbtest,
            "late.h" => self.late,
            "main.cpp" => self.main,
            _ => panic!("no file {file}"),
        }
    }

    fn sources(self) -> Sources {
        let sources = Sources::new("", self.main);
        for name in ["kb.h", "kbtest.h", "late.h"] {
            std::fs::write(sources.0.join(name), self.text(name)).unwrap();
        }
        sources
    }

    /// Runs `check` on the unit at both compatibility levels.
    fn run(self, check: impl Fn(Fixture<'_>) + Sync) {
        let sources = self.sources();
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                check(Fixture {
                    ast: fe.ast,
                    sm: fe.sm,
                    pp: fe.pp.record().unwrap(),
                    repro: self,
                    compat,
                });
            });
        }
    }
}

/// Locations and declarations of one parsed unit.
#[derive(Clone, Copy)]
struct Fixture<'f> {
    ast: &'f Ast,
    sm: &'f SourceManager,
    pp: &'f PpRecord,
    repro: Repro<'f>,
    compat: &'f str,
}

impl Fixture<'_> {
    fn file(self, name: &str) -> FileId {
        let sm = self.sm;
        sm.file_ids()
            .find(|&id| Path::new(sm.file_name(id)).file_name().is_some_and(|f| f == name))
            .unwrap_or_else(|| panic!("missing file {name}"))
    }

    fn file_of(self, decl: DeclId) -> String {
        let sm = self.sm;
        let loc = sm.expansion_loc(self.ast.decls.get(decl).loc());
        let (file, _) = sm.offset_of(loc).unwrap();
        Path::new(sm.file_name(file)).file_name().unwrap().to_string_lossy().into_owned()
    }

    /// The start of the first `needle` in `file`.
    fn at(self, file: &str, needle: &str) -> Loc {
        let text = self.repro.text(file);
        let offset = text.find(needle).unwrap_or_else(|| panic!("missing {needle:?} in {file}"));
        self.loc(file, offset)
    }

    /// The live location of byte `offset` of `file` (a header's inclusion
    /// range, not its buffer range).
    fn loc(self, file: &str, offset: usize) -> Loc {
        self.sm.unique_file_loc(self.file(file), u32::try_from(offset).unwrap()).unwrap()
    }

    fn sym(self, path: &[&str]) -> Vec<Symbol> {
        path.iter().map(|c| self.ast.symbols().intern(c)).collect()
    }

    /// The only written using-directive in `file`.
    fn directive(self, file: &str) -> DeclId {
        let ast = self.ast;
        let found: Vec<_> = ast
            .decls
            .ids()
            .filter(|&d| {
                let node = ast.decls.get(d);
                node.kind() == DeclKind::UsingDirective
                    && !node.has(DeclFlags::IMPLICIT)
                    && self.file_of(d) == file
            })
            .collect();
        let [d] = found[..] else { panic!("{} directives in {file}", found.len()) };
        d
    }

    /// The top-level `legacy` openings of `file`.
    fn legacy_openings(self, file: &str) -> Vec<DeclId> {
        let ast = self.ast;
        let legacy = ast.symbols().intern("legacy");
        ast.namespace_defs()
            .filter(|n| {
                n.parent == ast.tu
                    && ast.decls.get(n.decl).name().as_ident() == Some(legacy)
                    && self.file_of(n.decl) == file
            })
            .map(|n| n.decl)
            .collect()
    }

    /// The namespace `legacy` (the old root and the repro's nominee).
    fn legacy(self) -> NsRef {
        NsRef::Real(self.ast.primary_context(self.legacy_openings("kb.h")[0]))
    }

    /// The written-reference row that starts at the first `token` inside
    /// the first `spelling` of `file`.
    fn row(self, file: &str, spelling: &str, token: &str) -> WrittenRefId {
        let text = self.repro.text(file);
        let offset = text.find(spelling).unwrap() + spelling.find(token).unwrap();
        let at = self.loc(file, offset);
        self.ast
            .written_refs
            .iter()
            .find_map(|(id, row)| (row.range.lo == at).then_some(id))
            .unwrap_or_else(|| panic!("missing row for {token} in {spelling}"))
    }

    fn tag(self) -> String {
        format!("c{}", self.compat)
    }
}

/// What the client asks for: the pair of `kbtest.h`'s directive and the
/// stubs. `kb.h`'s openings move; every other opening stays.
#[derive(Clone)]
struct Plan {
    retained: Vec<Symbol>,
    guard: Option<(Loc, Vec<Symbol>)>,
    stubs: Vec<(DeclId, Loc, Vec<Symbol>, u64)>,
    directive: DeclId,
}

impl Plan {
    /// The repro's pair (`::legacy`, guarded by `::mason` before
    /// `namespace {`), with one stub for it at `stub_at` naming `path`.
    fn repro(fx: Fixture<'_>, stub_at: Option<Loc>, path: &[&str]) -> Self {
        let directive = fx.directive("kbtest.h");
        let site = fx.at("kbtest.h", SITE);
        Self {
            retained: fx.sym(&["legacy"]),
            guard: Some((site, fx.sym(&["mason"]))),
            stubs: stub_at.map(|at| (directive, at, fx.sym(path), STUB_ID)).into_iter().collect(),
            directive,
        }
    }

    fn pair(&self) -> SplitDirectivePair<'_> {
        SplitDirectivePair {
            retained_directive: self.directive,
            retained: &self.retained,
            guard: self.guard.as_ref().map(|(at, target)| SplitGuardedImport {
                at: *at,
                target,
                id: GUARD_ID,
            }),
        }
    }

    fn stubs(&self) -> Vec<SplitRetainedStub<'_>> {
        self.stubs
            .iter()
            .map(|(directive, at, path, id)| SplitRetainedStub {
                directive: *directive,
                at: *at,
                path,
                id: *id,
            })
            .collect()
    }

    fn moved(fx: Fixture<'_>) -> Vec<DeclId> {
        fx.legacy_openings("kb.h")
    }

    /// The session; `with_split_directive_pairs` when the plan has no stub.
    fn session<'a>(
        &self,
        fx: Fixture<'a>,
    ) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal> {
        let openings = Self::moved(fx);
        let segments: Vec<_> = openings
            .iter()
            .map(|&opening| OpeningWrapSegment {
                opening,
                start: None,
                end: None,
                side: SplitSide::Moved,
            })
            .collect();
        let pairs = [self.pair()];
        let mason = fx.ast.symbols().intern("mason");
        if self.stubs.is_empty() {
            RequalSession::with_split_directive_pairs(
                fx.ast,
                fx.sm,
                fx.pp,
                (&openings, &segments),
                mason,
                &[],
                &pairs,
            )
        } else {
            RequalSession::with_split_directive_pairs_and_stubs(
                fx.ast,
                fx.sm,
                fx.pp,
                (&openings, &segments),
                mason,
                &[],
                &pairs,
                &self.stubs(),
            )
        }
    }

    /// The projection alone, with the same inputs.
    fn lookup<'a>(&self, fx: Fixture<'a>) -> Result<NamespaceLookupAt<'a, 'static>, NsViewError> {
        let segments: Vec<_> = Self::moved(fx)
            .into_iter()
            .map(|opening| SplitSegment { opening, start: None, end: None, side: SplitSide::Moved })
            .collect();
        let mason = fx.ast.symbols().intern("mason");
        let pairs = [self.pair()];
        if self.stubs.is_empty() {
            NamespaceLookupAt::with_split_directive_pairs(
                fx.ast,
                fx.sm,
                &segments,
                mason,
                &[],
                &pairs,
            )
        } else {
            NamespaceLookupAt::with_split_directive_pairs_and_stubs(
                fx.ast,
                fx.sm,
                &segments,
                mason,
                &[],
                &pairs,
                &self.stubs(),
            )
        }
    }
}

fn stub_conflict(
    directive: DeclId,
    reason: SplitRetainedStubRefusal,
) -> SplitDirectivePairConflict {
    SplitDirectivePairConflict::RetainedStub(directive, reason)
}

/// The session refuses the stub by name. `at_stub`: the session's own
/// file-text check refused it (the refusal points at the stub's site),
/// not the projection.
fn assert_session_refuses(
    fx: Fixture<'_>,
    plan: &Plan,
    reason: SplitRetainedStubRefusal,
    at_stub: bool,
) {
    let refusal = plan.session(fx).err().unwrap_or_else(|| panic!("{} accepted", fx.tag()));
    let (_, stub_at, _, _) = plan.stubs[0];
    let stub_at = fx.sm.expansion_loc(stub_at);
    assert_eq!(
        (refusal.decl, refusal.reason, refusal.boundary == Some(stub_at)),
        (
            Some(plan.directive),
            RequalReason::DirectivePairs(stub_conflict(plan.directive, reason)),
            at_stub,
        ),
        "{}",
        fx.tag(),
    );
}

/// The projection refuses the stub by name.
fn assert_lookup_refuses(fx: Fixture<'_>, plan: &Plan, reason: SplitRetainedStubRefusal) {
    assert_eq!(
        plan.lookup(fx).err(),
        Some(NsViewError::InvalidDirectivePairs(stub_conflict(plan.directive, reason))),
        "{}",
        fx.tag(),
    );
}

/// Both layers refuse: the session in file text, the projection itself.
fn assert_both_refuse(
    fx: Fixture<'_>,
    plan: &Plan,
    session: SplitRetainedStubRefusal,
    lookup: SplitRetainedStubRefusal,
) {
    assert_session_refuses(fx, plan, session, true);
    assert_lookup_refuses(fx, plan, lookup);
}

/// Only the projection checks this: the session passes its refusal on.
fn assert_projection_refuses(fx: Fixture<'_>, plan: &Plan, reason: SplitRetainedStubRefusal) {
    assert_session_refuses(fx, plan, reason, false);
    assert_lookup_refuses(fx, plan, reason);
}

/// The repro and the qualified-only variant: refused today without the
/// stub (the rooted retained leg finds no `legacy` at the directive, whose
/// only earlier opening moves); with the stub the session builds, both
/// directive queries answer the original nominee, the stub's namespace is
/// the one later retained openings reopen, and the rows that read the pair
/// keep their bindings.
fn check_repro(fx: Fixture<'_>) {
    let tag = fx.tag();
    let legacy = fx.legacy();
    let site = fx.at("kbtest.h", SITE);

    // Before: no stub.
    let bare = Plan::repro(fx, None, &[]);
    assert_eq!(bare.lookup(fx).err(), Some(NsViewError::Unanswerable(bare.directive)), "{tag}");
    let refusal = bare.session(fx).err().unwrap();
    assert_eq!(
        (refusal.decl, refusal.reason),
        (Some(bare.directive), RequalReason::NoEvidence),
        "{tag}"
    );

    // After: the stub before `namespace {`.
    let plan = Plan::repro(fx, Some(site), &["legacy"]);
    let lookup = plan.lookup(fx).unwrap_or_else(|e| panic!("{tag}: {e:?}"));
    // (a), (b): the retained leg nominates the original nominee.
    assert_eq!(lookup.split_directive_nominee(plan.directive), Ok(legacy), "{tag}");
    assert_eq!(
        lookup.split_directive_respelling(plan.directive, &fx.sym(&["legacy"]), true),
        Ok(Some(legacy)),
        "{tag}"
    );
    assert_eq!(
        lookup.split_directive_respelling(plan.directive, &fx.sym(&["mason"]), true),
        Ok(Some(NsRef::New(0))),
        "{tag}"
    );
    // (a): `late.h`'s retained opening reopens the stub's namespace.
    if fx.repro.main == USE {
        assert_eq!(lookup.split_directive_nominee(fx.directive("main.cpp")), Ok(legacy), "{tag}");
    }

    let session = plan.session(fx).unwrap_or_else(|e| panic!("{tag}: {e:?}"));
    let tu = NsRef::Real(fx.ast.tu);
    // (c): exact lookups through both legs keep every binding as written.
    for (file, spelling, token) in [
        ("kbtest.h", "f(APInt a)", "APInt"),
        ("kbtest.h", "1ul == a", "=="),
        ("main.cpp", "legacy::stays()", "stays"),
        ("main.cpp", "f(APInt{1})", "APInt"),
        ("main.cpp", "f(APInt{1})", "f"),
    ] {
        let row = fx.row(file, spelling, token);
        assert_eq!(
            respell_admissible(&session, row, 0, tu, false),
            Ok(vec![]),
            "{tag} {file} {token}"
        );
    }
    let kept = session.check_kept_qualified_refs_in_file(fx.file("main.cpp"));
    assert!(kept.iter().all(|check| check.verdict.is_ok()), "{tag} {kept:?}");
}

#[test]
fn repro_certifies_with_a_stub_and_is_refused_without() {
    REPRO.run(check_repro);
}

#[test]
fn qualified_only_variant_certifies_with_a_stub_and_is_refused_without() {
    REPRO.main(USE_QUALIFIED).run(check_repro);
}

/// Post-merge pin for WP-5432 and WP-5433: a session carries either
/// retained-nominee stubs or client directive respellings, never both, and
/// each alone still certifies on the repro both packages reduce. Stubs
/// alone: `kbtest.h`'s directive kept as a pair with a stub. Respellings
/// alone: `kbtest.h`'s directive respelled to `::mason`, in a segments
/// session and in a pair session that keeps `main.cpp`'s directive as a
/// pair.
#[test]
fn after_the_merge_stubs_alone_and_respellings_alone_each_certify() {
    REPRO.run(|fx| {
        let tag = fx.tag();
        let tu = NsRef::Real(fx.ast.tu);
        let rows = [
            ("kbtest.h", "f(APInt a)", "APInt"),
            ("kbtest.h", "1ul == a", "=="),
            ("main.cpp", "legacy::stays()", "stays"),
            ("main.cpp", "f(APInt{1})", "APInt"),
            ("main.cpp", "f(APInt{1})", "f"),
        ];

        // Stubs alone (`with_split_directive_pairs_and_stubs`).
        let plan = Plan::repro(fx, Some(fx.at("kbtest.h", SITE)), &["legacy"]);
        let stubbed = plan.session(fx).unwrap_or_else(|e| panic!("{tag}: {e:?}"));
        assert_eq!(stubbed.respelled_directives(), [], "{tag}");
        for (file, spelling, token) in rows {
            let row = fx.row(file, spelling, token);
            assert_eq!(
                respell_admissible(&stubbed, row, 0, tu, false),
                Ok(vec![]),
                "{tag} stubs: {file} {token}"
            );
        }

        // Respellings alone (`with_respelled_split_segments` and
        // `with_respelled_split_directive_pairs`).
        let kbtest = fx.directive("kbtest.h");
        let mason = fx.sym(&["mason"]);
        let legacy = fx.sym(&["legacy"]);
        let resp = [SplitDirectiveRespelling {
            directive: kbtest,
            written: &mason,
            rooted: true,
            target: &mason,
        }];
        let openings = Plan::moved(fx);
        let segments: Vec<_> = openings
            .iter()
            .map(|&opening| OpeningWrapSegment {
                opening,
                start: None,
                end: None,
                side: SplitSide::Moved,
            })
            .collect();
        let options = PlacementOptions::default();
        let segmented = RequalSession::with_respelled_split_segments(
            fx.ast,
            fx.sm,
            fx.pp,
            (&openings, &segments),
            mason[0],
            &[],
            &resp,
            &options,
        )
        .unwrap_or_else(|e| panic!("{tag}: {e:?}"));
        let pair = SplitDirectivePair {
            retained_directive: fx.directive("main.cpp"),
            retained: &legacy,
            guard: Some(SplitGuardedImport {
                at: fx.at("main.cpp", "int main"),
                target: &mason,
                id: GUARD_ID,
            }),
        };
        let paired = RequalSession::with_respelled_split_directive_pairs(
            fx.ast,
            fx.sm,
            fx.pp,
            (&openings, &segments),
            mason[0],
            &[],
            &[pair],
            &resp,
            &options,
        )
        .unwrap_or_else(|e| panic!("{tag}: {e:?}"));
        let kb_row = fx.row("kbtest.h", "using namespace legacy;", "legacy");
        for (kind, session) in [("segments", &segmented), ("pair", &paired)] {
            assert_eq!(session.respelled_directives(), [kb_row], "{tag} {kind}");
            for (file, spelling, token) in rows {
                let row = fx.row(file, spelling, token);
                assert_eq!(
                    respell_admissible(session, row, 0, tu, false).map(|_| ()),
                    Ok(()),
                    "{tag} {kind}: {file} {token}"
                );
            }
        }
    });
}

/// clang compiles and runs the repro, its qualified-only variant, and both
/// as edited (stub, guarded import and retained leg in `kbtest.h`).
#[test]
fn clang_compiles_the_original_and_the_edited_repro() {
    let sources = REPRO.sources();
    let body = |main: &str| {
        main.lines().filter(|l| !l.starts_with("#include")).collect::<Vec<_>>().join("\n")
    };
    let kbtest = |kbtest: &str| kbtest.replace("#include \"kb.h\"\n", "");
    for main in [USE, USE_QUALIFIED] {
        let original = format!("{KB}{}{LATE}{}\n", kbtest(KBTEST), body(main));
        let edited = format!("{KB_EDITED}{KBTEST_EDITED}{LATE}{}\n", body(main));
        for compat in ["19", "22"] {
            clang(&sources, compat, &original, None);
            clang(&sources, compat, &edited, None);
            // Without the stub the retained leg names nothing.
            let bare = edited.replacen("namespace legacy {}\n", "", 1);
            clang(&sources, compat, &bare, Some("expected namespace name"));
        }
    }
}

/// (d) The stub inside the unnamed namespace: not at file scope.
#[test]
fn stub_inside_a_namespace_opening_is_refused() {
    REPRO.run(|fx| {
        let plan = Plan::repro(fx, Some(fx.at("kbtest.h", "using namespace legacy")), &["legacy"]);
        assert_both_refuse(fx, &plan, S::NotFileScope, S::NotFileScope);
    });
}

/// (d) The stub between the tokens of a file-scope declaration.
#[test]
fn stub_not_on_a_declaration_boundary_is_refused() {
    let kbtest = "#include \"kb.h\"\nconstexpr int k = 1;\nnamespace { using namespace legacy; constexpr bool f(APInt a) { return 1ul == a && k == 1; } }\n";
    REPRO.kbtest(kbtest).run(|fx| {
        let plan = Plan::repro(fx, Some(fx.at("kbtest.h", "int k")), &["legacy"]);
        assert_both_refuse(fx, &plan, S::NotDeclarationBoundary, S::NotFileScope);
    });
}

/// (d) The stub at a token of a macro expansion.
#[test]
fn stub_in_a_macro_expansion_is_refused() {
    let kbtest = "#include \"kb.h\"\n#define DECLARE constexpr int k = 1;\nDECLARE\nnamespace { using namespace legacy; constexpr bool f(APInt a) { return 1ul == a && k == 1; } }\n";
    REPRO.kbtest(kbtest).run(|fx| {
        let ast = fx.ast;
        let k = ast
            .decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == DeclKind::Var
                    && ast.decls.get(d).name().as_ident() == Some(ast.symbols().intern("k"))
            })
            .unwrap();
        let at = ast.decl_extent(k).unwrap().full.lo;
        assert!(at.is_macro(), "{}", fx.tag());
        let plan = Plan::repro(fx, Some(at), &["legacy"]);
        assert_both_refuse(fx, &plan, S::MacroSite, S::MacroSite);
    });
}

/// (d) A file position inside a macro invocation's argument text.
#[test]
fn stub_in_macro_argument_text_is_refused() {
    let kbtest = "#include \"kb.h\"\n#define ID(x) x\nID(constexpr int k = 1;)\nnamespace { using namespace legacy; constexpr bool f(APInt a) { return 1ul == a && k == 1; } }\n";
    REPRO.kbtest(kbtest).run(|fx| {
        let plan = Plan::repro(fx, Some(fx.at("kbtest.h", "constexpr int k")), &["legacy"]);
        assert_both_refuse(fx, &plan, S::MacroSite, S::NotFileScope);
    });
}

/// (d) The stub in `main.cpp`, not in `kbtest.h`'s include opening.
#[test]
fn stub_in_a_different_file_is_refused() {
    REPRO.run(|fx| {
        let plan = Plan::repro(fx, Some(fx.at("main.cpp", "int main")), &["legacy"]);
        assert_both_refuse(fx, &plan, S::DifferentOpening, S::DifferentOpening);
    });
}

/// The stub after the directive, at file scope in its file.
#[test]
fn stub_after_the_directive_is_refused() {
    let kbtest = "#include \"kb.h\"\nnamespace { using namespace legacy; constexpr bool f(APInt a) { return 1ul == a; } }\nconstexpr int k = 1;\n";
    REPRO.kbtest(kbtest).run(|fx| {
        let plan = Plan::repro(fx, Some(fx.at("kbtest.h", "constexpr int k")), &["legacy"]);
        assert_projection_refuses(fx, &plan, S::AfterDirective);
    });
}

/// (d) A path component is an active macro at the site: the stub's text
/// would expand. With `namespace` an active macro, the site is refused
/// before that: placement cannot certify the file's scope structure.
#[test]
fn stub_name_that_is_a_macro_is_refused() {
    for name in ["legacy", "namespace"] {
        let kbtest = format!(
            "#include \"kb.h\"\n#define {name} {name}\nconstexpr int k = 1;\nconstexpr int k1 = 1;\n#undef {name}\nconstexpr int k2 = 1;\nnamespace {{ using namespace legacy; constexpr bool f(APInt a) {{ return 1ul == a && k + k1 + k2 == 3; }} }}\n"
        );
        REPRO.kbtest(&kbtest).run(|fx| {
            let mut plan =
                Plan::repro(fx, Some(fx.at("kbtest.h", "constexpr int k1")), &["legacy"]);
            if name == "legacy" {
                let symbol = fx.sym(&[name])[0];
                assert_session_refuses(fx, &plan, S::MacroName(symbol), true);
            } else {
                // A guarded import written after a `namespace` macro is
                // refused on its own; this pair has no guard.
                plan.guard = None;
                assert_session_refuses(fx, &plan, S::NotDeclarationBoundary, true);
            }
        });
    }
}

/// The stub before `#include "kb.h"`, which holds the first opening of
/// `legacy`, declares it earlier. `kb.h` is `before` and then the repro.
fn check_declared_earlier(before: &str, clang_error: &str) {
    let kb = format!("{before}{KB}");
    let kbtest = "#include \"kb.h\"\nnamespace { using namespace legacy; constexpr bool f(APInt a) { return 1ul == a; } }\n";
    let repro = REPRO.kb(&kb).kbtest(kbtest);
    repro.run(|fx| {
        let plan = Plan::repro(fx, Some(fx.at("kbtest.h", "#include")), &["legacy"]);
        let legacy = fx.ast.primary_context(fx.legacy_openings("kb.h")[0]);
        assert_projection_refuses(fx, &plan, S::PrecedesFirstOpening(legacy));
    });
    // The stub there would change the lookup: clang rejects the edited unit.
    let sources = repro.sources();
    let unit = kbtest.replace("#include \"kb.h\"\n", "");
    let original = format!("{kb}{unit}{LATE}int main() {{ return f(APInt{{1}}) ? 0 : 1; }}\n");
    let edited = format!("namespace legacy {{}}\n{original}");
    for compat in ["19", "22"] {
        clang(&sources, compat, &original, None);
        clang(&sources, compat, &edited, Some(clang_error));
    }
}

/// (d) A different `legacy`, reached through a using-directive, until the
/// first opening of `::legacy`.
#[test]
fn stub_before_a_lookup_of_another_legacy_through_a_directive_is_refused() {
    check_declared_earlier(
        "namespace w { namespace legacy { constexpr int x = 3; } }\nnamespace z { using namespace w; constexpr int y = legacy::x; }\n",
        "is ambiguous",
    );
}

/// (d) A variable named `legacy` found from an enclosing scope (the global
/// namespace, through a using-directive) until the first opening.
#[test]
fn stub_before_a_lookup_of_a_variable_named_legacy_is_refused() {
    check_declared_earlier(
        "namespace w { constexpr int legacy = 4; }\nnamespace z { using namespace w; constexpr int y = legacy + 1; }\n",
        "is ambiguous",
    );
}

/// (d) A lookup that finds declarations of `legacy` in two namespaces (an
/// overload set nominated by two directives) until the first opening.
#[test]
fn stub_before_an_ambiguous_lookup_of_legacy_is_refused() {
    check_declared_earlier(
        "namespace w1 { constexpr int legacy(int) { return 1; } }\nnamespace w2 { constexpr int legacy(long) { return 2; } }\nnamespace z { using namespace w1; using namespace w2; constexpr int y = legacy(1); }\n",
        "is ambiguous",
    );
}

/// (d) A non-namespace entity named `legacy` in the global namespace's
/// inline set. kiln accepts this unit; clang rejects it. The stub's own
/// check refuses rather than trusting the front end.
#[test]
fn stub_conflicting_with_a_non_namespace_legacy_is_refused() {
    let kb = format!("inline namespace v {{ constexpr int legacy = 7; }}\n{KB}");
    let repro = REPRO.kb(&kb);
    repro.run(|fx| {
        let ast = fx.ast;
        let var = ast
            .decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == DeclKind::Var
                    && ast.decls.get(d).name().as_ident() == Some(ast.symbols().intern("legacy"))
            })
            .unwrap();
        let plan = Plan::repro(fx, Some(fx.at("kbtest.h", SITE)), &["legacy"]);
        assert_projection_refuses(fx, &plan, S::ConflictingDeclaration(var));
    });
    let sources = repro.sources();
    let program = format!("{kb}namespace legacy {{}}\nint main() {{}}\n");
    for compat in ["19", "22"] {
        clang(&sources, compat, &program, Some("different kind of symbol"));
    }
}

/// (d) An inline namespace on the path: the stub, written without
/// `inline`, would become the first opening of `legacy::v1` once `kb.h`'s
/// opening moves.
#[test]
fn stub_through_an_inline_namespace_is_refused() {
    let kb = "namespace legacy { inline namespace v1 { struct APInt { int v; }; constexpr bool operator==(unsigned long, const APInt& a) { return a.v == 1; } } }\n";
    let kbtest = "#include \"kb.h\"\nnamespace { using namespace legacy::v1; constexpr bool f(APInt a) { return 1ul == a; } }\n";
    let late = "namespace legacy { inline namespace v1 { constexpr int stays() { return 2; } } }\n";
    REPRO.kb(kb).kbtest(kbtest).late(late).main(USE_QUALIFIED).run(|fx| {
        let mut plan = Plan::repro(fx, Some(fx.at("kbtest.h", SITE)), &["legacy", "v1"]);
        plan.retained = fx.sym(&["legacy", "v1"]);
        plan.guard = None;
        let ast = fx.ast;
        let v1 = ast.primary_context(ast.using_target(plan.directive).unwrap());
        assert_projection_refuses(fx, &plan, S::InlineNamespace(v1));
    });
}

/// (d) A path that does not name the pair's original nominee.
#[test]
fn stub_path_not_naming_the_nominee_is_refused() {
    REPRO.run(|fx| {
        for path in [&["mason"][..], &["legacy", "APInt"], &[], &["legacy", "legacy"]] {
            let plan = Plan::repro(fx, Some(fx.at("kbtest.h", SITE)), path);
            assert_projection_refuses(fx, &plan, S::WrongPath);
        }
    });
}

/// A stub for a directive without a pair, two stubs for one directive, and
/// a stub whose identifier is the guard's.
#[test]
fn stub_without_its_pair_or_duplicated_is_refused() {
    REPRO.run(|fx| {
        let site = fx.at("kbtest.h", SITE);
        let mut plan = Plan::repro(fx, Some(site), &["legacy"]);
        let other = fx.directive("main.cpp");
        plan.stubs[0].0 = other;
        let refusal = plan.session(fx).err().unwrap();
        assert_eq!(
            (refusal.decl, refusal.reason, refusal.boundary),
            (
                Some(other),
                RequalReason::DirectivePairs(stub_conflict(other, S::NoPair)),
                Some(site)
            ),
            "{}",
            fx.tag()
        );
        assert_eq!(
            plan.lookup(fx).err(),
            Some(NsViewError::InvalidDirectivePairs(stub_conflict(other, S::NoPair))),
        );

        let mut plan = Plan::repro(fx, Some(site), &["legacy"]);
        plan.stubs.push(plan.stubs[0].clone());
        plan.stubs[1].3 = STUB_ID + 1;
        assert_projection_refuses(fx, &plan, S::Duplicate);

        let mut plan = Plan::repro(fx, Some(site), &["legacy"]);
        plan.stubs[0].3 = GUARD_ID;
        assert_projection_refuses(fx, &plan, S::Duplicate);
    });
}

/// The independence proof with a stub. A stub's checks do not depend on
/// which side an opening takes (every opening of the chain counts for
/// `PrecedesFirstOpening`, and every declaration of the name for
/// `ConflictingDeclaration`), so the proof needs no stub-specific evidence:
/// the moved and the later retained opening of `legacy` affect the pair, an
/// inline namespace and an unrelated namespace of the global namespace do
/// not.
#[test]
fn independence_with_a_stub() {
    let late = format!("inline namespace q {{}}\nnamespace other {{}}\n{LATE}");
    REPRO.late(&late).run(|fx| {
        let plan = Plan::repro(fx, Some(fx.at("kbtest.h", SITE)), &["legacy"]);
        let session = plan.session(fx).unwrap_or_else(|e| panic!("{}: {e:?}", fx.tag()));
        let ast = fx.ast;
        let named = |name: &str| {
            let sym = ast.symbols().intern(name);
            ast.namespace_defs()
                .find(|n| {
                    n.parent == ast.tu && ast.decls.get(n.decl).name().as_ident() == Some(sym)
                })
                .unwrap()
                .decl
        };
        for (opening, expected) in [
            (fx.legacy_openings("kb.h")[0], false),
            (fx.legacy_openings("late.h")[0], false),
            (named("q"), true),
            (named("other"), true),
        ] {
            let expected = if expected {
                SplitOpeningIndependence::Independent
            } else {
                SplitOpeningIndependence::Affected(vec![opening])
            };
            assert_eq!(
                session.split_directive_pair_independence(&[opening], &[]),
                expected,
                "{}",
                fx.tag()
            );
        }
    });
}
