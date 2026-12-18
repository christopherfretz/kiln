//! WP-5435: retained-nominee stubs (WP-5433) and client respellings of
//! written using-directives (WP-5432) in one requalification session.
//! Reduced from real code: a refactoring client moves everything of
//! `legacy` but `stays` to the new root `acme`. A test source includes a
//! header whose `using namespace legacy;` it retargets to `using namespace
//! ::acme;` (`kbtest.h`) and another whose directive it keeps as a pair
//! with a stub `namespace legacy {}` (`kbpair.h`), in either include order.
//! `RequalSession::with_respelled_split_directive_pairs_and_stubs` (and
//! `NamespaceLookupAt::with_respelled_split_directive_pairs_and_stubs`)
//! take both in one projection ([namespace.udir], [namespace.def],
//! [basic.lookup.unqual], [basic.lookup.qual], [namespace.qual]).

use kiln_ast::Ast;
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::ns_lookup::{SplitDirectiveRespellingConflict, SplitSegment};
use kiln_driver::{
    OpeningWrapSegment, PlacementOptions, SplitDirectivePair, SplitDirectivePairConflict,
    SplitDirectiveRespelling, SplitGuardedImport, SplitRetainedStub, SplitRetainedStubRefusal,
    SplitSegmentRefusal, SplitSide, respell_admissible, respell_admissible_written,
};
use kiln_pp::PpRecord;
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, Loc, SourceManager};

use super::member::clang;
use super::*;

use SplitDirectiveRespellingConflict as C;
use SplitRetainedStubRefusal as S;

const GUARD_ID: u64 = 0x5435_0001;
const STUB_ID: u64 = 0x5435_1000;

const KB: &str = "#pragma once\nnamespace legacy { struct APInt { int v; }; constexpr bool operator==(unsigned long, const APInt& a) { return a.v == 1; } }\n";
/// The header whose directive the client retargets to `::acme` (WP-5432).
const KBTEST: &str = "#include \"kb.h\"\nnamespace { using namespace legacy; constexpr bool f(APInt a) { return 1ul == a; } }\n";
/// The header whose directive the client keeps as a pair with a stub
/// before `namespace {` (WP-5433).
const KBPAIR: &str = "#include \"kb.h\"\nnamespace { using namespace legacy; constexpr bool g(APInt a) { return 1ul == a; } }\n";
const LATE: &str = "namespace legacy { constexpr int stays() { return 2; } }\n";

/// The stub, the guard stub and the guarded import go before this token.
const SITE: &str = "namespace {";

/// `main.cpp` including `first` and `second`, then `late.h`.
fn main_text(first: &str, second: &str) -> String {
    format!(
        "#include \"{first}\"\n#include \"{second}\"\n#include \"late.h\"\nusing namespace legacy;\nint main() {{ return f(APInt{{1}}) && g(APInt{{1}}) && legacy::stays() == 2 ? 0 : 1; }}\n"
    )
}

/// The two include orders: the respelled header first, the stubbed one
/// first.
const ORDERS: [(&str, &str); 2] = [("kbtest.h", "kbpair.h"), ("kbpair.h", "kbtest.h")];

/// One translation unit: `main.cpp` and its headers.
struct Unit {
    files: Vec<(&'static str, String)>,
}

impl Unit {
    fn new(headers: &[(&'static str, &str)], main: &str) -> Self {
        let mut files: Vec<_> = headers.iter().map(|&(n, t)| (n, t.to_owned())).collect();
        files.push(("main.cpp", main.to_owned()));
        Self { files }
    }

    /// The basic unit in `order`.
    fn basic((first, second): (&str, &str)) -> Self {
        Self::new(
            &[("kb.h", KB), ("kbtest.h", KBTEST), ("kbpair.h", KBPAIR), ("late.h", LATE)],
            &main_text(first, second),
        )
    }

    fn text(&self, name: &str) -> &str {
        self.files
            .iter()
            .find(|(n, _)| *n == name)
            .map_or_else(|| panic!("no file {name}"), |(_, t)| t.as_str())
    }

    fn sources(&self) -> Sources {
        let sources = Sources::new("", self.text("main.cpp"));
        for (name, text) in &self.files {
            std::fs::write(sources.0.join(name), text).unwrap();
        }
        sources
    }

    /// Runs `check` on the unit at both compatibility levels.
    fn run(&self, check: impl Fn(Fx<'_>) + Sync) {
        let sources = self.sources();
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                check(Fx {
                    ast: fe.ast,
                    sm: fe.sm,
                    pp: fe.pp.record().unwrap(),
                    unit: self,
                    compat,
                });
            });
        }
    }
}

/// Locations and declarations of one parsed unit.
#[derive(Clone, Copy)]
struct Fx<'f> {
    ast: &'f Ast,
    sm: &'f SourceManager,
    pp: &'f PpRecord,
    unit: &'f Unit,
    compat: &'f str,
}

impl Fx<'_> {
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

    /// The live location of byte `offset` of `file`.
    fn loc(self, file: &str, offset: usize) -> Loc {
        self.sm.unique_file_loc(self.file(file), u32::try_from(offset).unwrap()).unwrap()
    }

    /// The start of the first `needle` in `file`.
    fn at(self, file: &str, needle: &str) -> Loc {
        let text = self.unit.text(file);
        let offset = text.find(needle).unwrap_or_else(|| panic!("missing {needle:?} in {file}"));
        self.loc(file, offset)
    }

    fn sym(self, path: &[&str]) -> Vec<Symbol> {
        path.iter().map(|c| self.ast.symbols().intern(c)).collect()
    }

    /// The written using-directives of `file`, in declaration order.
    fn directives(self, file: &str) -> Vec<DeclId> {
        let ast = self.ast;
        ast.decls
            .ids()
            .filter(|&d| {
                let node = ast.decls.get(d);
                node.kind() == DeclKind::UsingDirective
                    && !node.has(DeclFlags::IMPLICIT)
                    && self.file_of(d) == file
            })
            .collect()
    }

    /// The only written using-directive in `file`.
    fn directive(self, file: &str) -> DeclId {
        let found = self.directives(file);
        let [d] = found[..] else { panic!("{} directives in {file}", found.len()) };
        d
    }

    /// The top-level `name` openings of `file`.
    fn openings(self, file: &str, name: &str) -> Vec<DeclId> {
        let ast = self.ast;
        let sym = ast.symbols().intern(name);
        ast.namespace_defs()
            .filter(|n| {
                n.parent == ast.tu
                    && ast.decls.get(n.decl).name().as_ident() == Some(sym)
                    && self.file_of(n.decl) == file
            })
            .map(|n| n.decl)
            .collect()
    }

    /// The namespace `legacy`.
    fn legacy(self) -> NsRef {
        NsRef::Real(self.ast.primary_context(self.openings("kb.h", "legacy")[0]))
    }

    /// The written-reference row that starts at the first `token` inside
    /// the first `spelling` of `file`.
    fn row(self, file: &str, spelling: &str, token: &str) -> WrittenRefId {
        let text = self.unit.text(file);
        let offset = text.find(spelling).unwrap_or_else(|| panic!("missing {spelling:?}"))
            + spelling.find(token).unwrap();
        let at = self.loc(file, offset);
        self.ast
            .written_refs
            .iter()
            .find_map(|(id, row)| (row.range.lo == at).then_some(id))
            .unwrap_or_else(|| panic!("missing row for {token} in {spelling}"))
    }

    /// `row` keeps its binding as written in `session`.
    fn as_written(
        self,
        session: &RequalSession<'_, '_>,
        (file, spelling, token): (&str, &str, &str),
    ) -> Result<(), RequalReason> {
        let row = self.row(file, spelling, token);
        respell_admissible(session, row, 0, NsRef::Real(self.ast.tu), false).map(|_| ())
    }

    fn tag(self) -> String {
        format!("c{}", self.compat)
    }
}

/// A client plan: `kb.h`'s `legacy` openings move to `acme`, with directive
/// pairs, retained-nominee stubs and respellings.
/// A pair: its directive, retained path, and guard site, path and id.
type PairPlan = (DeclId, Vec<Symbol>, Option<(Loc, Vec<Symbol>, u64)>);

#[derive(Clone, Default)]
struct Plan {
    pairs: Vec<PairPlan>,
    stubs: Vec<(DeclId, Loc, Vec<Symbol>, u64)>,
    respellings: Vec<(DeclId, Vec<Symbol>, bool, Vec<Symbol>)>,
}

impl Plan {
    /// The pair of `directive`, retained as `::retained`, guarded by
    /// `::guard` before `SITE` in its file, with guard identifier `id`.
    fn pair(mut self, fx: Fx<'_>, directive: DeclId, retained: &[&str], guard: &[&str]) -> Self {
        let id = GUARD_ID + self.pairs.len() as u64;
        let site = fx.at(&fx.file_of(directive), SITE);
        self.pairs.push((directive, fx.sym(retained), Some((site, fx.sym(guard), id))));
        self
    }

    /// A stub for `directive` at `at` spelling `path`.
    fn stub_at(mut self, fx: Fx<'_>, directive: DeclId, at: Loc, path: &[&str]) -> Self {
        let id = STUB_ID + self.stubs.len() as u64;
        self.stubs.push((directive, at, fx.sym(path), id));
        self
    }

    /// A stub for `directive` before `SITE` in its file.
    fn stub(self, fx: Fx<'_>, directive: DeclId, path: &[&str]) -> Self {
        let at = fx.at(&fx.file_of(directive), SITE);
        self.stub_at(fx, directive, at, path)
    }

    /// A respelling of `directive` to `written` (rooted when `rooted`)
    /// that must nominate `::target`.
    fn respell(
        mut self,
        fx: Fx<'_>,
        directive: DeclId,
        (written, rooted): (&[&str], bool),
        target: &[&str],
    ) -> Self {
        self.respellings.push((directive, fx.sym(written), rooted, fx.sym(target)));
        self
    }

    fn pair_inputs(&self) -> Vec<SplitDirectivePair<'_>> {
        self.pairs
            .iter()
            .map(|(directive, retained, guard)| SplitDirectivePair {
                retained_directive: *directive,
                retained,
                guard: guard.as_ref().map(|(at, target, id)| SplitGuardedImport {
                    at: *at,
                    target,
                    id: *id,
                }),
            })
            .collect()
    }

    fn stub_inputs(&self) -> Vec<SplitRetainedStub<'_>> {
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

    fn respelling_inputs(&self) -> Vec<SplitDirectiveRespelling<'_>> {
        self.respellings
            .iter()
            .map(|(directive, written, rooted, target)| SplitDirectiveRespelling {
                directive: *directive,
                written,
                rooted: *rooted,
                target,
            })
            .collect()
    }

    fn moved(fx: Fx<'_>) -> (Vec<DeclId>, Vec<OpeningWrapSegment>) {
        let openings = fx.openings("kb.h", "legacy");
        let segments = openings
            .iter()
            .map(|&opening| OpeningWrapSegment {
                opening,
                start: None,
                end: None,
                side: SplitSide::Moved,
            })
            .collect();
        (openings, segments)
    }

    fn lowered(fx: Fx<'_>) -> Vec<SplitSegment> {
        Self::moved(fx)
            .1
            .iter()
            .map(|s| SplitSegment { opening: s.opening, start: s.start, end: s.end, side: s.side })
            .collect()
    }

    /// The session through the WP-5435 constructor.
    fn session<'a>(&self, fx: Fx<'a>) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal> {
        let (openings, segments) = Self::moved(fx);
        RequalSession::with_respelled_split_directive_pairs_and_stubs(
            fx.ast,
            fx.sm,
            fx.pp,
            (&openings, &segments),
            fx.sym(&["acme"])[0],
            &[],
            (&self.pair_inputs(), &self.stub_inputs()),
            &self.respelling_inputs(),
        )
    }

    /// The projection through the WP-5435 constructor.
    fn lookup<'a>(&self, fx: Fx<'a>) -> Result<NamespaceLookupAt<'a, 'static>, NsViewError> {
        NamespaceLookupAt::with_respelled_split_directive_pairs_and_stubs(
            fx.ast,
            fx.sm,
            &Self::lowered(fx),
            fx.sym(&["acme"])[0],
            &[],
            &self.pair_inputs(),
            &self.stub_inputs(),
            &self.respelling_inputs(),
        )
    }

    /// The session with no pair, through the WP-5432 segments constructor.
    fn segments_session<'a>(
        &self,
        fx: Fx<'a>,
    ) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal> {
        assert!(self.pairs.is_empty() && self.stubs.is_empty());
        let (openings, segments) = Self::moved(fx);
        RequalSession::with_respelled_split_segments(
            fx.ast,
            fx.sm,
            fx.pp,
            (&openings, &segments),
            fx.sym(&["acme"])[0],
            &[],
            &self.respelling_inputs(),
            &PlacementOptions::default(),
        )
    }

    /// The projection with no pair, through the WP-5432 segments
    /// constructor.
    fn segments_lookup<'a>(
        &self,
        fx: Fx<'a>,
    ) -> Result<NamespaceLookupAt<'a, 'static>, NsViewError> {
        NamespaceLookupAt::with_respelled_split_segments(
            fx.ast,
            fx.sm,
            None,
            &Self::lowered(fx),
            fx.sym(&["acme"])[0],
            &[],
            &self.respelling_inputs(),
        )
    }

    /// The same plan with its stubs, respellings and pairs listed in
    /// reverse.
    fn reversed(&self) -> Self {
        let mut plan = self.clone();
        plan.pairs.reverse();
        plan.stubs.reverse();
        plan.respellings.reverse();
        plan
    }
}

/// The refusal of `result`, which must name `decl`.
fn refusal(
    result: Result<RequalSession<'_, '_>, SplitSegmentRefusal>,
    decl: DeclId,
) -> RequalReason {
    let Some(refusal) = result.err() else { panic!("the session is accepted") };
    assert_eq!(refusal.decl, Some(decl), "{refusal:?}");
    refusal.reason
}

#[allow(non_snake_case)]
fn R(conflict: SplitDirectiveRespellingConflict) -> RequalReason {
    RequalReason::DirectiveRespelling(conflict)
}

/// The basic plan: `kbtest.h`'s directive respelled to `::acme`,
/// `kbpair.h`'s kept as the pair `::legacy` / `::acme` with a stub.
fn basic_plan(fx: Fx<'_>) -> Plan {
    let kbtest = fx.directive("kbtest.h");
    let kbpair = fx.directive("kbpair.h");
    Plan::default().pair(fx, kbpair, &["legacy"], &["acme"]).stub(fx, kbpair, &["legacy"]).respell(
        fx,
        kbtest,
        (&["acme"], true),
        &["acme"],
    )
}

/// The rows of the basic unit that keep their bindings.
const BASIC_ROWS: [(&str, &str, &str); 8] = [
    ("kbtest.h", "f(APInt a)", "APInt"),
    ("kbtest.h", "1ul == a", "=="),
    ("kbpair.h", "g(APInt a)", "APInt"),
    ("kbpair.h", "1ul == a", "=="),
    ("main.cpp", "f(APInt{1})", "APInt"),
    ("main.cpp", "f(APInt{1})", "f"),
    ("main.cpp", "g(APInt{1})", "g"),
    ("main.cpp", "legacy::stays()", "stays"),
];

/// (1) The respelled header and the stubbed pair share one unit, in both
/// include orders. Before: a plan with only one of them is refused or
/// leaves rows unanswerable. After: one session holds both, the respelled
/// directive nominates the moved `::acme`, the pair's retained leg the
/// original `legacy`, every row keeps its binding, and the respelled text
/// certifies on its row.
#[test]
fn respelled_and_stubbed_headers_certify_in_one_session() {
    for order in ORDERS {
        Unit::basic(order).run(|fx| {
            let tag = format!("{} {order:?}", fx.tag());
            let kbtest = fx.directive("kbtest.h");
            let kbpair = fx.directive("kbpair.h");
            let plan = basic_plan(fx);

            // Without the stub the pair's retained leg names nothing.
            let mut bare = plan.clone();
            bare.stubs.clear();
            assert_eq!(bare.lookup(fx).err(), Some(NsViewError::Unanswerable(kbpair)), "{tag}");
            let refused = bare.session(fx).err().unwrap();
            assert_eq!(
                (refused.decl, refused.reason),
                (Some(kbpair), RequalReason::NoEvidence),
                "{tag}"
            );
            // Without the respelling, `kbtest.h`'s text dangles when it
            // comes first. After `kbpair.h` it finds the stub's `legacy`,
            // and `APInt` is found through the guarded `using namespace
            // ::acme;` at file scope.
            let mut unrespelled = plan.clone();
            unrespelled.respellings.clear();
            let stubbed = unrespelled.session(fx).unwrap_or_else(|e| panic!("{tag}: {e:?}"));
            let expected =
                if order.0 == "kbtest.h" { Err(RequalReason::NoEvidence) } else { Ok(()) };
            assert_eq!(
                fx.as_written(&stubbed, ("kbtest.h", "f(APInt a)", "APInt")),
                expected,
                "{tag}"
            );

            let lookup = plan.lookup(fx).unwrap_or_else(|e| panic!("{tag}: {e:?}"));
            let moved = lookup.split_directive_nominee(kbtest).unwrap();
            assert_eq!(lookup.path(moved), Ok(Some(fx.sym(&["acme"]))), "{tag}");
            assert!(matches!(moved, NsRef::New(_)), "{tag} {moved:?}");
            assert!(lookup.split_directive_respelled(kbtest), "{tag}");
            assert_eq!(lookup.split_directive_nominee(kbpair), Ok(fx.legacy()), "{tag}");
            assert!(!lookup.split_directive_respelled(kbpair), "{tag}");

            let session = plan.session(fx).unwrap_or_else(|e| panic!("{tag}: {e:?}"));
            let kb_row = fx.row("kbtest.h", "using namespace legacy;", "legacy");
            assert_eq!(session.respelled_directives(), [kb_row], "{tag}");
            for row in BASIC_ROWS {
                assert_eq!(fx.as_written(&session, row), Ok(()), "{tag} {row:?}");
            }
            assert_eq!(
                respell_admissible_written(&session, kb_row, 1, moved, &fx.sym(&["acme"]), true),
                Ok(()),
                "{tag}"
            );
        });
    }
}

/// The edited unit: `kb.h` renamed, `kbtest.h` retargeted, `kbpair.h`
/// with the stub, the guard stub, the guarded import and the retained leg.
fn edited_program(order: (&str, &str), stub: bool) -> String {
    let kb = "namespace acme { struct APInt { int v; }; constexpr bool operator==(unsigned long, const APInt& a) { return a.v == 1; } }\n";
    let kbtest =
        "namespace { using namespace ::acme; constexpr bool f(APInt a) { return 1ul == a; } }\n";
    let kbpair = format!(
        "{}namespace acme {{}}\nusing namespace ::acme;\nnamespace {{ using namespace ::legacy; constexpr bool g(APInt a) {{ return 1ul == a; }} }}\n",
        if stub { "namespace legacy {}\n" } else { "" }
    );
    let header = |name: &str| if name == "kbtest.h" { kbtest.to_owned() } else { kbpair.clone() };
    format!(
        "{kb}{}{}{LATE}{}",
        header(order.0),
        header(order.1),
        body(&main_text(order.0, order.1))
    )
}

/// A unit's text without `#pragma once` and `#include` lines.
fn body(text: &str) -> String {
    text.lines()
        .filter(|l| !l.starts_with("#include") && !l.starts_with("#pragma"))
        .flat_map(|l| [l, "\n"])
        .collect()
}

/// (1) clang 19 and 22 compile and run the original and the edited unit in
/// both include orders; without the stub the retained leg names nothing.
#[test]
fn clang_compiles_the_original_and_the_edited_unit_in_both_orders() {
    let sources = Sources::new("", "");
    for order in ORDERS {
        let header = |name: &str| body(if name == "kbtest.h" { KBTEST } else { KBPAIR });
        let original = format!(
            "{}{}{}{LATE}{}",
            body(KB),
            header(order.0),
            header(order.1),
            body(&main_text(order.0, order.1))
        );
        for compat in ["19", "22"] {
            clang(&sources, compat, &original, None);
            clang(&sources, compat, &edited_program(order, true), None);
            clang(&sources, compat, &edited_program(order, false), Some("expected namespace name"));
        }
    }
}

/// (2) A directive the client both keeps as a stubbed pair and respells is
/// refused, naming it: a respelling of a pair's retained directive is the
/// existing `PairDirective` refusal, whatever the respelled text and
/// whatever order the respellings are listed in.
#[test]
fn directive_both_stubbed_and_respelled_is_refused_by_name() {
    for order in ORDERS {
        Unit::basic(order).run(|fx| {
            let tag = format!("{} {order:?}", fx.tag());
            let kbpair = fx.directive("kbpair.h");
            for (written, target) in [(&["legacy"][..], &["legacy"][..]), (&["acme"], &["acme"])] {
                let plan = basic_plan(fx).respell(fx, kbpair, (written, true), target);
                for plan in [plan.clone(), plan.reversed()] {
                    assert_eq!(
                        refusal(plan.session(fx), kbpair),
                        R(C::PairDirective(kbpair)),
                        "{tag} {written:?}"
                    );
                    assert_eq!(
                        plan.lookup(fx).err(),
                        Some(NsViewError::InvalidDirectiveRespelling(C::PairDirective(kbpair))),
                        "{tag} {written:?}"
                    );
                }
            }
        });
    }
}

/// `kb.h` holds a namespace `acme` inside `legacy`; the whole opening moves,
/// so `legacy::acme` becomes `acme::acme`. `kbpair.h` keeps `using namespace
/// legacy::acme;` as a pair with the stub `namespace legacy { namespace acme
/// {} }`, and `late.h` reopens `legacy` with a directive the client
/// respells.
const NESTED_KB: &str =
    "#pragma once\nnamespace legacy { namespace acme { struct Tag { int v; }; } }\n";
const NESTED_PAIR: &str = "#include \"kb.h\"\nnamespace { using namespace legacy::acme; constexpr int g(Tag t) { return t.v; } }\n";
const NESTED_LATE: &str =
    "namespace legacy { using namespace acme; constexpr int stays() { return 2; } }\n";
const NESTED_MAIN: &str = "#include \"kbpair.h\"\n#include \"late.h\"\nint main() { return g({1}) == 1 && legacy::stays() == 2 ? 0 : 1; }\n";
/// The same without `kbpair.h`: no pair and no stub.
const NESTED_MAIN_ALONE: &str =
    "#include \"kb.h\"\n#include \"late.h\"\nint main() { return legacy::stays() == 2 ? 0 : 1; }\n";

fn nested(main: &str) -> Unit {
    Unit::new(&[("kb.h", NESTED_KB), ("kbpair.h", NESTED_PAIR), ("late.h", NESTED_LATE)], main)
}

/// The nested plan: the pair `::legacy::acme` / `::acme::acme` with its
/// stub, and `late.h`'s directive respelled to `written`, which must
/// nominate `::target`.
fn nested_plan(fx: Fx<'_>, written: (&[&str], bool), target: &[&str]) -> Plan {
    let pair = fx.directive("kbpair.h");
    Plan::default()
        .pair(fx, pair, &["legacy", "acme"], &["acme", "acme"])
        .stub(fx, pair, &["legacy", "acme"])
        .respell(fx, fx.directive("late.h"), written, target)
}

/// (3) A stub that changes what a respelled directive resolves to is
/// refused. Without the pair and its stub, `legacy::acme` moves whole and
/// `late.h`'s directive is read by an inferred respelling to the moved
/// `::acme::acme`, on which `acme::acme` written in `legacy` certifies: it
/// finds the new root `::acme` from `legacy`. With the stub, `acme` inside
/// `legacy` finds the stub's `legacy::acme` first, which has no member
/// `acme`: the client respelling `acme::acme` is refused by name
/// ([basic.lookup.unqual], [namespace.qual]). The rooted `::acme::acme` and
/// the retained part `::legacy::acme` certify with the stub.
#[test]
fn stub_changing_a_respelled_directive_is_refused() {
    nested(NESTED_MAIN_ALONE).run(|fx| {
        let tag = fx.tag();
        let late = fx.directive("late.h");
        // `legacy::acme` moves whole: the split reads the directive by an
        // inferred respelling to the moved `::acme::acme`, on which the
        // relative `acme::acme` certifies. A client respelling of it is
        // refused as such.
        let plain = Plan::default();
        let lookup = plain.segments_lookup(fx).unwrap_or_else(|e| panic!("{tag}: {e:?}"));
        let moved = lookup.split_directive_nominee(late).unwrap();
        assert_eq!(lookup.path(moved), Ok(Some(fx.sym(&["acme", "acme"]))), "{tag}");
        assert!(!lookup.split_directive_respelled(late), "{tag}");
        let session = plain.segments_session(fx).unwrap_or_else(|e| panic!("{tag}: {e:?}"));
        let row = fx.row("late.h", "using namespace acme;", "acme");
        assert_eq!(session.respelled_directives(), [row], "{tag}");
        let acme_acme = fx.sym(&["acme", "acme"]);
        assert_eq!(
            respell_admissible_written(&session, row, 1, moved, &acme_acme, false),
            Ok(()),
            "{tag}"
        );
        let client =
            Plan::default().respell(fx, late, (&["acme", "acme"], false), &["acme", "acme"]);
        assert_eq!(
            refusal(client.segments_session(fx), late),
            R(C::InferredRespelling(late)),
            "{tag}"
        );
    });
    nested(NESTED_MAIN).run(|fx| {
        let tag = fx.tag();
        let late = fx.directive("late.h");
        let plan = nested_plan(fx, (&["acme", "acme"], false), &["acme", "acme"]);
        assert_eq!(refusal(plan.session(fx), late), R(C::WrongTarget(late)), "{tag}");
        assert_eq!(
            plan.lookup(fx).err(),
            Some(NsViewError::InvalidDirectiveRespelling(C::WrongTarget(late))),
            "{tag}"
        );
        for (written, target) in [
            ((&["acme", "acme"][..], true), &["acme", "acme"][..]),
            ((&["legacy", "acme"], true), &["legacy", "acme"]),
        ] {
            let plan = nested_plan(fx, written, target);
            let lookup = plan.lookup(fx).unwrap_or_else(|e| panic!("{tag} {written:?}: {e:?}"));
            let nominee = lookup.split_directive_nominee(late).unwrap();
            assert_eq!(lookup.path(nominee), Ok(Some(fx.sym(target))), "{tag} {written:?}");
            let session = plan.session(fx).unwrap_or_else(|e| panic!("{tag} {written:?}: {e:?}"));
            // The pair's retained leg nominates the stub's `legacy::acme`.
            let retained = lookup.split_directive_nominee(fx.directive("kbpair.h")).unwrap();
            assert!(matches!(retained, NsRef::Real(_)), "{tag} {retained:?}");
            assert_eq!(lookup.path(retained), Ok(Some(fx.sym(&["legacy", "acme"]))), "{tag}");
            assert_eq!(
                fx.as_written(&session, ("kbpair.h", "g(Tag t)", "Tag")),
                Ok(()),
                "{tag} {written:?}"
            );
        }
    });
}

/// (3) clang agrees: the original unit and the edited one with the rooted
/// respelling compile and run; with the relative `acme::acme` after the
/// stub, `acme` names the stub's `legacy::acme`.
#[test]
fn clang_rejects_a_respelling_the_stub_changes() {
    let sources = Sources::new("", "");
    let original =
        format!("{}{}{NESTED_LATE}{}", body(NESTED_KB), body(NESTED_PAIR), body(NESTED_MAIN));
    let edited = |late: &str| {
        format!(
            "namespace acme {{ namespace acme {{ struct Tag {{ int v; }}; }} }}\nnamespace legacy {{ namespace acme {{}} }}\nnamespace acme {{ namespace acme {{}} }}\nusing namespace ::acme::acme;\nnamespace {{ using namespace ::legacy::acme; constexpr int g(Tag t) {{ return t.v; }} }}\n{}{}",
            NESTED_LATE.replace("using namespace acme;", late),
            body(NESTED_MAIN)
        )
    };
    for compat in ["19", "22"] {
        clang(&sources, compat, &original, None);
        clang(&sources, compat, &edited("using namespace ::acme::acme;"), None);
        clang(&sources, compat, &edited("using namespace ::legacy::acme;"), None);
        clang(
            &sources,
            compat,
            &edited("using namespace acme::acme;"),
            Some("no namespace named 'acme' in namespace 'legacy::acme'"),
        );
    }
}

/// (4) The other direction. The stub's own checks read declarations only
/// (its path, its site, the first opening of each namespace, and what the
/// whole unit declares with each name in the holding scope), never a
/// nomination, so no respelling can change them; the projection answers
/// every lookup with the stub and the respellings together. What a
/// respelling can rely on is the stub itself: `kbtest.h`'s directive
/// respelled to the retained `::legacy` resolves only after the stub. With
/// `kbtest.h` first it names nothing there and is refused; with `kbpair.h`
/// first it nominates the stub's namespace, the session builds, and
/// `kbtest.h`'s rows keep their bindings through the pair's guarded
/// `using namespace ::acme;` at file scope, which precedes them.
#[test]
fn respelling_that_relies_on_the_stub_is_position_exact() {
    for order in ORDERS {
        Unit::basic(order).run(|fx| {
            let tag = format!("{} {order:?}", fx.tag());
            let kbtest = fx.directive("kbtest.h");
            let mut plan = basic_plan(fx);
            plan.respellings.clear();
            let plan = plan.respell(fx, kbtest, (&["legacy"], true), &["legacy"]);
            if order.0 == "kbtest.h" {
                assert_eq!(refusal(plan.session(fx), kbtest), R(C::WrongTarget(kbtest)), "{tag}");
                assert_eq!(
                    plan.lookup(fx).err(),
                    Some(NsViewError::InvalidDirectiveRespelling(C::WrongTarget(kbtest))),
                    "{tag}"
                );
            } else {
                let lookup = plan.lookup(fx).unwrap_or_else(|e| panic!("{tag}: {e:?}"));
                assert_eq!(lookup.split_directive_nominee(kbtest), Ok(fx.legacy()), "{tag}");
                let session = plan.session(fx).unwrap_or_else(|e| panic!("{tag}: {e:?}"));
                for row in [("kbtest.h", "f(APInt a)", "APInt"), ("kbtest.h", "1ul == a", "==")] {
                    assert_eq!(fx.as_written(&session, row), Ok(()), "{tag} {row:?}");
                }
            }
        });
    }
}

/// The respelled header alone: `kbtest.h` and `late.h`.
fn respelled_only() -> Unit {
    Unit::new(
        &[("kb.h", KB), ("kbtest.h", KBTEST), ("late.h", LATE)],
        "#include \"kbtest.h\"\n#include \"late.h\"\nusing namespace legacy;\nint main() { return f(APInt{1}) && legacy::stays() == 2 ? 0 : 1; }\n",
    )
}

/// The stubbed header alone: `kbpair.h` and `late.h`.
fn stubbed_only() -> Unit {
    Unit::new(
        &[("kb.h", KB), ("kbpair.h", KBPAIR), ("late.h", LATE)],
        "#include \"kbpair.h\"\n#include \"late.h\"\nint main() { return g(APInt{1}) && legacy::stays() == 2 ? 0 : 1; }\n",
    )
}

/// What a session answers: its respelled directive rows and each listed
/// row's verdict.
fn answers(
    fx: Fx<'_>,
    session: &RequalSession<'_, '_>,
    rows: &[(&str, &str, &str)],
) -> (Vec<WrittenRefId>, Vec<Result<(), RequalReason>>) {
    (session.respelled_directives(), rows.iter().map(|&row| fx.as_written(session, row)).collect())
}

/// (5) Respellings alone, through the new constructor with no stub and
/// through `with_respelled_split_directive_pairs` (WP-5432), give the same
/// answer: the same refusal, or the same respelled rows and verdicts.
#[test]
fn respellings_alone_certify_as_before() {
    let options = PlacementOptions::default();
    respelled_only().run(|fx| {
        let tag = fx.tag();
        let kbtest = fx.directive("kbtest.h");
        let rows = [
            ("kbtest.h", "f(APInt a)", "APInt"),
            ("kbtest.h", "1ul == a", "=="),
            ("main.cpp", "f(APInt{1})", "APInt"),
            ("main.cpp", "legacy::stays()", "stays"),
        ];
        let main_dir = fx.directive("main.cpp");
        for target in [&["acme"][..], &["nope"]] {
            // A pair (any pair constructor needs one) on `main.cpp`'s
            // directive, guarded before `int main`.
            let mut plan = Plan::default().respell(fx, kbtest, (target, true), target);
            plan.pairs.push((
                main_dir,
                fx.sym(&["legacy"]),
                Some((fx.at("main.cpp", "int main"), fx.sym(&["acme"]), GUARD_ID)),
            ));
            let (openings, segments) = Plan::moved(fx);
            let old = RequalSession::with_respelled_split_directive_pairs(
                fx.ast,
                fx.sm,
                fx.pp,
                (&openings, &segments),
                fx.sym(&["acme"])[0],
                &[],
                &plan.pair_inputs(),
                &plan.respelling_inputs(),
                &options,
            );
            let new = plan.session(fx);
            match (&old, &new) {
                (Ok(old), Ok(new)) => {
                    let answer = answers(fx, new, &rows);
                    assert_eq!(answers(fx, old, &rows), answer, "{tag} {target:?}");
                    assert_eq!(answer.1, vec![Ok(()); rows.len()], "{tag} {target:?}");
                }
                (Err(old), Err(new)) => {
                    assert_eq!((old.decl, &old.reason), (new.decl, &new.reason), "{tag}");
                    assert_eq!(new.reason, R(C::WrongTarget(kbtest)), "{tag}");
                }
                _ => {
                    panic!("{tag} {target:?}: {:?} vs {:?}", old.as_ref().err(), new.as_ref().err())
                }
            }
            let old = NamespaceLookupAt::with_respelled_split_directive_pairs(
                fx.ast,
                fx.sm,
                &Plan::lowered(fx),
                fx.sym(&["acme"])[0],
                &[],
                &plan.pair_inputs(),
                &plan.respelling_inputs(),
            );
            let new = plan.lookup(fx);
            assert_eq!(
                old.as_ref().map(|l| l.split_directive_nominee(kbtest)).map_err(Clone::clone),
                new.as_ref().map(|l| l.split_directive_nominee(kbtest)).map_err(Clone::clone),
                "{tag} {target:?}"
            );
        }
    });
}

/// (5) Stubs alone, through the new constructor with no respelling and
/// through `with_split_directive_pairs_and_stubs` (WP-5433), give the same
/// answer: the same refusal, or the same rows and verdicts.
#[test]
fn stubs_alone_certify_as_before() {
    stubbed_only().run(|fx| {
        let tag = fx.tag();
        let kbpair = fx.directive("kbpair.h");
        let rows = [
            ("kbpair.h", "g(APInt a)", "APInt"),
            ("kbpair.h", "1ul == a", "=="),
            ("main.cpp", "g(APInt{1})", "g"),
            ("main.cpp", "legacy::stays()", "stays"),
        ];
        let good = fx.at("kbpair.h", SITE);
        let inside = fx.at("kbpair.h", "using namespace legacy");
        for at in [good, inside] {
            let plan = Plan::default().pair(fx, kbpair, &["legacy"], &["acme"]).stub_at(
                fx,
                kbpair,
                at,
                &["legacy"],
            );
            let (openings, segments) = Plan::moved(fx);
            let old = RequalSession::with_split_directive_pairs_and_stubs(
                fx.ast,
                fx.sm,
                fx.pp,
                (&openings, &segments),
                fx.sym(&["acme"])[0],
                &[],
                &plan.pair_inputs(),
                &plan.stub_inputs(),
            );
            let new = plan.session(fx);
            match (&old, &new) {
                (Ok(old), Ok(new)) => {
                    let answer = answers(fx, new, &rows);
                    assert_eq!(answers(fx, old, &rows), answer, "{tag}");
                    assert_eq!(answer, (vec![], vec![Ok(()); rows.len()]), "{tag}");
                }
                (Err(old), Err(new)) => {
                    assert_eq!(
                        (old.decl, &old.reason, old.boundary),
                        (new.decl, &new.reason, new.boundary),
                        "{tag}"
                    );
                    assert_eq!(
                        new.reason,
                        RequalReason::DirectivePairs(SplitDirectivePairConflict::RetainedStub(
                            kbpair,
                            S::NotFileScope
                        )),
                        "{tag}"
                    );
                }
                _ => panic!("{tag}: {:?} vs {:?}", old.as_ref().err(), new.as_ref().err()),
            }
            let old = NamespaceLookupAt::with_split_directive_pairs_and_stubs(
                fx.ast,
                fx.sm,
                &Plan::lowered(fx),
                fx.sym(&["acme"])[0],
                &[],
                &plan.pair_inputs(),
                &plan.stub_inputs(),
            );
            let new = plan.lookup(fx);
            assert_eq!(
                old.as_ref().map(|l| l.split_directive_nominee(kbpair)).map_err(Clone::clone),
                new.as_ref().map(|l| l.split_directive_nominee(kbpair)).map_err(Clone::clone),
                "{tag}"
            );
            if at == good {
                assert_eq!(new.unwrap().split_directive_nominee(kbpair), Ok(fx.legacy()), "{tag}");
            }
        }
    });
}

/// `kb.h` with a nested `legacy::inner`; `kbpair.h` with two directives in
/// one opening (`legacy` and `legacy::inner`: pairs need distinct
/// nominees), each kept as a pair with its stub; `kbtest2.h` a second
/// respelled header.
const KB2: &str = "#pragma once\nnamespace legacy { namespace inner { constexpr int z = 1; } struct APInt { int v; }; constexpr bool operator==(unsigned long, const APInt& a) { return a.v == 1; } }\n";
const KBPAIR2: &str = "#include \"kb.h\"\nnamespace { using namespace legacy; using namespace legacy::inner; constexpr bool g(APInt a) { return 1ul == a && z == 1; } }\n";
const KBTEST2: &str = "#include \"kb.h\"\nnamespace { using namespace legacy; constexpr bool h(APInt a) { return 1ul == a; } }\n";

fn two_each(order: (&str, &str)) -> Unit {
    let main = main_text(order.0, order.1)
        .replace("#include \"late.h\"", "#include \"kbtest2.h\"\n#include \"late.h\"")
        .replace("g(APInt{1}) &&", "g(APInt{1}) && h(APInt{1}) &&");
    Unit::new(
        &[
            ("kb.h", KB2),
            ("kbtest.h", KBTEST),
            ("kbtest2.h", KBTEST2),
            ("kbpair.h", KBPAIR2),
            ("late.h", LATE),
        ],
        &main,
    )
}

/// The nominee paths of `kbpair.h`'s two directives.
const TWO_PATHS: [&[&str]; 2] = [&["legacy"], &["legacy", "inner"]];

/// The two-each plan: both of `kbpair.h`'s directives kept as stubbed
/// pairs (stubs at `stub_at`), both respelled headers retargeted to
/// `::acme`.
fn two_each_plan(fx: Fx<'_>, stub_at: Loc) -> Plan {
    let pairs = fx.directives("kbpair.h");
    let mut plan = Plan::default();
    for (&d, path) in pairs.iter().zip(TWO_PATHS) {
        let guard: Vec<&str> = std::iter::once("acme").chain(path[1..].iter().copied()).collect();
        plan = plan.pair(fx, d, path, &guard);
    }
    for (&d, path) in pairs.iter().zip(TWO_PATHS) {
        plan = plan.stub_at(fx, d, stub_at, path);
    }
    for file in ["kbtest.h", "kbtest2.h"] {
        plan = plan.respell(fx, fx.directive(file), (&["acme"], true), &["acme"]);
    }
    plan
}

/// Every permutation of the plan's pairs, stubs and respellings.
fn permutations(plan: &Plan) -> Vec<Plan> {
    let mut out = Vec::new();
    for flip in 0..8u8 {
        let mut p = plan.clone();
        if flip & 1 != 0 {
            p.pairs.reverse();
        }
        if flip & 2 != 0 {
            p.stubs.reverse();
        }
        if flip & 4 != 0 {
            p.respellings.reverse();
        }
        out.push(p);
    }
    out
}

/// (6) Listing the stubs, the respellings or the pairs in another order
/// gives the same answer, in both include orders: the same respelled rows
/// and verdicts when the plan certifies, the same refusal naming the
/// earliest directive in the unit when it does not.
#[test]
fn list_order_does_not_change_the_answer() {
    let rows = [
        ("kbtest.h", "f(APInt a)", "APInt"),
        ("kbtest2.h", "h(APInt a)", "APInt"),
        ("kbpair.h", "g(APInt a)", "APInt"),
        ("kbpair.h", "z == 1", "z"),
        ("main.cpp", "g(APInt{1})", "g"),
        ("main.cpp", "legacy::stays()", "stays"),
    ];
    for order in ORDERS {
        two_each(order).run(|fx| {
            let tag = format!("{} {order:?}", fx.tag());
            let pairs = fx.directives("kbpair.h");
            let first = pairs[0];
            let tested = [fx.directive("kbtest.h"), fx.directive("kbtest2.h")];

            // Certifies.
            let plan = two_each_plan(fx, fx.at("kbpair.h", SITE));
            let mut expected_rows: Vec<_> = ["kbtest.h", "kbtest2.h"]
                .iter()
                .map(|file| fx.row(file, "using namespace legacy;", "legacy"))
                .collect();
            expected_rows.sort();
            for p in permutations(&plan) {
                let session = p.session(fx).unwrap_or_else(|e| panic!("{tag}: {e:?}"));
                let (mut respelled, verdicts) = answers(fx, &session, &rows);
                respelled.sort();
                assert_eq!(respelled, expected_rows, "{tag}");
                assert_eq!(verdicts, vec![Ok(()); rows.len()], "{tag}");
                let lookup = p.lookup(fx).unwrap_or_else(|e| panic!("{tag}: {e:?}"));
                for (&d, path) in pairs.iter().zip(TWO_PATHS) {
                    let nominee = lookup.split_directive_nominee(d).unwrap();
                    assert!(matches!(nominee, NsRef::Real(_)), "{tag} {nominee:?}");
                    assert_eq!(lookup.path(nominee), Ok(Some(fx.sym(path))), "{tag}");
                }
            }

            // Two stubs inside the opening: the session's site check and
            // the projection both name the first directive.
            let inside = two_each_plan(fx, fx.at("kbpair.h", "using namespace legacy"));
            let stub = |reason| SplitDirectivePairConflict::RetainedStub(first, reason);
            for p in permutations(&inside) {
                let refused = p.session(fx).err().unwrap_or_else(|| panic!("{tag}: accepted"));
                assert_eq!(
                    (refused.decl, refused.reason),
                    (Some(first), RequalReason::DirectivePairs(stub(S::NotFileScope))),
                    "{tag}"
                );
                assert_eq!(
                    p.lookup(fx).err(),
                    Some(NsViewError::InvalidDirectivePairs(stub(S::NotFileScope))),
                    "{tag}"
                );
            }

            // Both paired directives also respelled: the first is named.
            let mut both = plan.clone();
            for (&d, path) in pairs.iter().zip(TWO_PATHS) {
                both = both.respell(fx, d, (path, true), path);
            }
            for p in permutations(&both) {
                assert_eq!(refusal(p.session(fx), first), R(C::PairDirective(first)), "{tag}");
                assert_eq!(
                    p.lookup(fx).err(),
                    Some(NsViewError::InvalidDirectiveRespelling(C::PairDirective(first))),
                    "{tag}"
                );
            }

            // Both respelled headers retargeted to nothing: the earlier one
            // in the unit (`kbtest.h`, in both include orders) is named.
            let mut wrong = plan.clone();
            for r in &mut wrong.respellings {
                r.1 = fx.sym(&["nope"]);
                r.3 = fx.sym(&["nope"]);
            }
            let earliest = tested[0];
            for p in permutations(&wrong) {
                assert_eq!(refusal(p.session(fx), earliest), R(C::WrongTarget(earliest)), "{tag}");
            }
        });
    }
}

/// (6) Two respellings the projection accepts and the session refuses when
/// it certifies the respelled text on the directives' rows: a macro `acme`
/// is active at both (`#define acme acme` around each directive), so the
/// new component cannot be written there. In every list order the refusal
/// names the directive earlier in the unit.
#[test]
fn list_order_does_not_change_which_uncertified_respelling_is_named() {
    let guarded = |text: &str| {
        text.replace("namespace {", "#define acme acme\nnamespace {")
            .replace("} }\n", "} }\n#undef acme\n")
    };
    let (kbtest, kbtest2) = (guarded(KBTEST), guarded(KBTEST2));
    let unit = Unit::new(
        &[
            ("kb.h", KB),
            ("kbtest.h", &kbtest),
            ("kbtest2.h", &kbtest2),
            ("kbpair.h", KBPAIR),
            ("late.h", LATE),
        ],
        "#include \"kbtest.h\"\n#include \"kbpair.h\"\n#include \"kbtest2.h\"\n#include \"late.h\"\nint main() { return f(legacy::APInt{1}) && g(legacy::APInt{1}) && h(legacy::APInt{1}) && legacy::stays() == 2 ? 0 : 1; }\n",
    );
    unit.run(|fx| {
        let tag = fx.tag();
        let kbpair = fx.directive("kbpair.h");
        let first = fx.directive("kbtest.h");
        let plan = Plan::default()
            .pair(fx, kbpair, &["legacy"], &["acme"])
            .stub(fx, kbpair, &["legacy"])
            .respell(fx, first, (&["acme"], true), &["acme"])
            .respell(fx, fx.directive("kbtest2.h"), (&["acme"], true), &["acme"]);
        assert!(plan.lookup(fx).is_ok(), "{tag}");
        for p in [plan.clone(), plan.reversed()] {
            assert_eq!(
                refusal(p.session(fx), first),
                RequalReason::QualifierIsMacro(fx.sym(&["acme"])[0]),
                "{tag}"
            );
        }
    });
}
