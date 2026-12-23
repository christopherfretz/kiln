//! Generated programs and sessions for the refusal reason of a row through a
//! `using`-declaration of a scoped or class-scope enumerator (WP-5642), and
//! the session notation that the fixed tests of WP-5642 share.
//!
//! `KILN_WP5642_PROGRAMS` and `KILN_WP5642_SEED` choose another set (default:
//! 40 programs of seed 1), and `KILN_WP5642_DUMP` names a file that receives
//! each program with its sessions and one line per row, so that two compilers
//! can be compared.

use std::fmt::Write as _;

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::written_refs::{RefRole, RouteKind};
use kiln_pp::PpRecord;
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, SourceManager};

use super::*;

/// A parsed unit and the file, with its text, that writes the namespaces.
#[derive(Clone, Copy)]
pub(super) struct Program<'a> {
    pub(super) ast: &'a Ast,
    pub(super) sm: &'a SourceManager,
    pub(super) pp: &'a PpRecord,
    pub(super) file: FileId,
    pub(super) text: &'a str,
}

impl<'a> Program<'a> {
    pub(super) fn new(fe: &'a FrontEnd<'a, '_>, text: &'a str) -> Self {
        let pp = fe.pp.record().unwrap();
        Self { ast: fe.ast, sm: fe.sm, pp, file: fe.main_file.unwrap(), text }
    }

    fn ns_name(self, ns: DeclId) -> &'a str {
        if ns == self.ast.tu {
            return "::";
        }
        let name = self.ast.decls.get(ns).name().as_ident().expect("named namespace");
        self.ast.symbols().as_str(name)
    }

    fn is_named(self, decl: DeclId, name: &str) -> bool {
        let written = self.ast.decls.get(decl).name().as_ident();
        written.is_some_and(|written| self.ast.symbols().as_str(written) == name)
    }

    /// `::`, `N<k>` for the k-th new namespace, or the name of a namespace.
    fn ns(self, name: &str) -> NsRef {
        if name == "::" {
            return NsRef::Real(self.ast.tu);
        }
        if let Some(k) = name.strip_prefix('N').and_then(|k| k.parse().ok()) {
            return NsRef::New(k);
        }
        let ns = self.ast.decls.ids().find(|&d| {
            self.ast.decls.get(d).kind() == DeclKind::Namespace && self.is_named(d, name)
        });
        let ns = ns.unwrap_or_else(|| panic!("no namespace {name}"));
        NsRef::Real(self.ast.primary_context(ns))
    }

    fn real(self, name: &str) -> DeclId {
        let NsRef::Real(ns) = self.ns(name) else { panic!("{name} is not in the program") };
        ns
    }

    /// The namespace whose member `decl` is, through linkage blocks, `export`
    /// blocks and unscoped enumerations; `None` for a class or block member.
    fn home(self, decl: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        let mut at = ast.decls.get(decl).ctx();
        while let Some(ctx) = at {
            at = match ast.decls.get(ctx).kind() {
                DeclKind::Namespace | DeclKind::TranslationUnit => {
                    return Some(ast.primary_context(ctx));
                }
                DeclKind::LinkageSpec | DeclKind::Export => ast.decls.lexical_ctx(ctx),
                DeclKind::Enum if ast.is_transparent(ctx) => ast.decls.get(ctx).ctx(),
                _ => return None,
            };
        }
        None
    }

    /// The declaration spelled `text`, or `text@k` for occurrence `k`; `!text`
    /// is an enumerator, found by its name. `&ns::name` is the first member of
    /// that name, or its `using`-declaration: an imported declaration has no
    /// extent.
    fn decl(self, spelling: &str) -> DeclId {
        if let Some((ns, name)) = spelling.strip_prefix('&').and_then(|s| s.split_once("::")) {
            let ns = self.real(ns);
            let is_it = |&d: &DeclId| self.is_named(d, name) && self.home(d) == Some(ns);
            let found = self.ast.decls.ids().find(is_it);
            let found = found.unwrap_or_else(|| panic!("no declaration {spelling}"));
            return self.ast.shadow_using(found).unwrap_or(found);
        }
        let (text, k) = spelling.rsplit_once('@').unwrap_or((spelling, "0"));
        let (text, enumerator) = text.strip_prefix('!').map_or((text, false), |t| (t, true));
        let offset = self.text.match_indices(text).nth(k.parse().unwrap());
        let offset = offset.unwrap_or_else(|| panic!("no {spelling:?} in\n{}", self.text)).0;
        let offset = u32::try_from(offset).unwrap();
        let is_it = |&d: &DeclId| {
            let kind = self.ast.decls.get(d).kind();
            !matches!(kind, DeclKind::Namespace | DeclKind::UsingShadow | DeclKind::Export)
                && enumerator == (kind == DeclKind::EnumConstant)
                && self.ast.decl_extent(d).is_some_and(|e| {
                    // One file can have several location ranges.
                    let lo = if enumerator { e.name.lo } else { e.full.lo };
                    self.sm.offset_of(lo) == Some((self.file, offset))
                })
        };
        let found = self.ast.decls.ids().find(is_it);
        found.unwrap_or_else(|| panic!("no declaration at {spelling:?} in\n{}", self.text))
    }

    pub(super) fn show(self, answer: Result<NsRef, RequalReason>) -> String {
        match answer {
            Ok(NsRef::Real(ns)) => format!("Ok({})", self.ns_name(ns)),
            Ok(NsRef::New(k)) => format!("Ok(N{k})"),
            Err(reason) => format!("{reason:?}"),
        }
    }

    /// Whether `found` is a shadow of a namespace-scope `using`-declaration of
    /// a scoped or class-scope enumerator; then the namespace of the
    /// declaration.
    fn enumerator_shadow(self, found: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        let target = ast.strip_shadow(found);
        if ast.decls.get(found).kind() != DeclKind::UsingShadow
            || ast.decls.get(target).kind() != DeclKind::EnumConstant
            || self.home(target).is_some()
        {
            return None;
        }
        self.home(ast.shadow_using(found)?)
    }
}

/// The entries of a session, written as `;`-separated operations:
/// `new <parent> <name>`, `rehome <ns> <ns>`, `rename <ns> <path>`,
/// `remove <decl>`, `add <ns> <decl>`.
#[derive(Default)]
pub(super) struct Entries {
    new_ns: Vec<NewNs>,
    rehome_ns: Vec<(DeclId, NsRef)>,
    rename_ns: Vec<(DeclId, Vec<Symbol>)>,
    add: Vec<(NsRef, DeclId)>,
    remove: Vec<(NsRef, DeclId)>,
}

impl Entries {
    fn parse(program: Program<'_>, text: &str) -> Self {
        let mut out = Self::default();
        let symbols = program.ast.symbols();
        for operation in text.split("; ").filter(|o| !o.is_empty()) {
            let (what, rest) = operation.split_once(' ').unwrap();
            let pair = || rest.split_once(' ').unwrap();
            match what {
                "new" => out.new_ns.push(NewNs {
                    parent: program.ns(pair().0),
                    name: symbols.intern(pair().1),
                    inline: false,
                }),
                "rehome" => {
                    out.rehome_ns.push((program.real(pair().0), program.ns(pair().1)));
                }
                "rename" => {
                    let path = pair().1.split("::").map(|name| symbols.intern(name)).collect();
                    out.rename_ns.push((program.real(pair().0), path));
                }
                "remove" => {
                    let decl = program.decl(rest);
                    out.remove.push((NsRef::Real(program.home(decl).unwrap()), decl));
                }
                "add" => out.add.push((program.ns(pair().0), program.decl(pair().1))),
                _ => panic!("{operation}"),
            }
        }
        out
    }
}

/// Runs `check` with the session that `entries` writes.
pub(super) fn with_session(
    program: Program<'_>,
    entries: &str,
    check: impl FnOnce(&RequalSession<'_, '_>),
) {
    let entries = Entries::parse(program, entries);
    let rename_ns: Vec<_> = entries.rename_ns.iter().map(|(ns, path)| (*ns, &path[..])).collect();
    let cf = NsCounterfactual {
        new_ns: &entries.new_ns,
        rehome_ns: &entries.rehome_ns,
        rename_ns: &rename_ns,
        add: &entries.add,
        remove: &entries.remove,
        ..NsCounterfactual::NONE
    };
    check(&RequalSession::new(program.ast, program.sm, program.pp, &cf));
}

/// The path of `ns` in the program (`edited` is `None`) or in the session.
fn path(program: Program<'_>, edited: Option<&RequalSession<'_, '_>>, ns: DeclId) -> Vec<Symbol> {
    let mut names = Vec::new();
    if let Some(session) = edited {
        let mut at = Some(NsRef::Real(ns));
        while let Some(ns) = at.filter(|&ns| ns != NsRef::Real(program.ast.tu)) {
            let projected = session.projected_namespace(ns).unwrap();
            names.extend(projected.name);
            at = projected.parent;
        }
    } else {
        let mut at = Some(ns);
        while let Some(ns) = at.filter(|&ns| ns != program.ast.tu) {
            names.push(program.ast.decls.get(ns).name().as_ident().unwrap());
            at = program.home(ns);
        }
    }
    names
}

/// The refusal of a row all of whose routes find an enumerator shadow, in a
/// session with entries: the recorded routes up to the first one whose
/// `using`-declaration stays in place reach two namespaces, or not.
fn expected_refusal(
    program: Program<'_>,
    session: &RequalSession<'_, '_>,
    homes: &[DeclId],
) -> RequalReason {
    let mut places = Vec::new();
    for &home in homes {
        let place = match session.projected_namespace(NsRef::Real(home)) {
            Ok(projected) => projected.namespace,
            Err(RequalReason::QualifierUnstable) => return RequalReason::QualifierUnstable,
            Err(_) => return RequalReason::NotNamespaceMember,
        };
        if place == NsRef::Real(home)
            && path(program, None, home) == path(program, Some(session), home)
        {
            break;
        }
        places.push(place);
        if places[0] != place {
            return RequalReason::QualifierUnstable;
        }
    }
    RequalReason::NotNamespaceMember
}

#[derive(Default)]
struct Seen {
    ill_formed: usize,
    unstable: usize,
    no_member: usize,
    dump: String,
}

fn check_program(tag: &str, compat: &str, source: &str, sessions: &[String]) -> Option<Seen> {
    let sources = Sources::new("", source);
    let main = sources.0.join("main.cpp");
    let args = [
        "-std=c++20".to_owned(),
        "--target=x86_64-unknown-linux-gnu".to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fclang-compat={compat}"),
        main.to_str().unwrap().to_owned(),
    ];
    let mut options = FrontEndOptions::default();
    options.written_refs = true;
    options.decl_extents = true;
    options.pp_record = true;
    options.token_table = true;
    options.record_lookups = true;
    let report = run_front_end("kiln++", &args, options, |fe| {
        let program = Program::new(fe, source);
        let mut seen = Seen::default();
        for (s, entries) in sessions.iter().enumerate() {
            let gate = entries.contains("remove ") || entries.contains("add ");
            with_session(program, entries, |session| {
                for (id, row) in program.ast.written_refs.iter() {
                    if !matches!(row.role, RefRole::Expr | RefRole::UsingDecl | RefRole::Nns) {
                        continue;
                    }
                    let Some((_, lo)) = program.sm.offset_of(row.range.lo) else { continue };
                    let at = format!("{tag}|c{compat}|s{s}|{lo}|{:?}", row.role);
                    check_row(program, session, id, gate, &at, &mut seen);
                }
            });
        }
        seen
    })
    .unwrap();
    // A generated name can be ambiguous.
    (report.errors == 0).then(|| report.value.unwrap())
}

fn check_row(
    program: Program<'_>,
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    gate: bool,
    at: &str,
    seen: &mut Seen,
) {
    let refs = &program.ast.written_refs;
    let answer = session.projected_ref_owner(id);
    let found: Vec<DeclId> = refs
        .routes(id)
        .iter()
        .filter(|r| matches!(r.kind, RouteKind::Qualified { .. } | RouteKind::Ordinary { .. }))
        .map(|r| r.found)
        .collect();
    // The found set of a dependent call holds functions and templates only.
    let set = refs.found_at_definition(id).map_or(&[][..], |set| set.decls);
    assert!(set.iter().all(|e| program.enumerator_shadow(e.found).is_none()), "{at}");
    let homes: Vec<DeclId> =
        found.iter().filter_map(|&found| program.enumerator_shadow(found)).collect();
    let names: Vec<&str> = homes.iter().map(|&home| program.ns_name(home)).collect();
    let line = format!("{at}|{}|{}", names.join(","), program.show(answer));
    if gate && !homes.is_empty() {
        match answer {
            Err(RequalReason::QualifierUnstable) => seen.unstable += 1,
            Err(RequalReason::NotNamespaceMember) => seen.no_member += 1,
            _ => panic!("{line}: a gated row leaves with neither refusal\n{}", program.text),
        }
        if homes.len() == found.len() && refs.get(id).role == RefRole::Expr {
            let want = expected_refusal(program, session, &homes);
            assert_eq!(answer, Err(want), "{line}\n{}", program.text);
        }
    }
    writeln!(seen.dump, "{line}").unwrap();
}

/// A linear congruential generator: the sets must not depend on a library.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 =
            self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % limit
    }

    fn percent(&mut self, chance: usize) -> bool {
        self.below(100) < chance
    }
}

const NAMES: [&str; 5] = ["a", "b", "c", "d", "e"];
const DIRECT: [&str; 5] = [
    "using ext::E::a;",
    "using ext::E::b;",
    "using ext::S::c;",
    "using ext::S::K::d;",
    "using ext::e;",
];
const PRELUDE: &str = "\
namespace ext { enum class E { a = 4, b = 5 }; struct S { enum U { c = 6 }; enum class K { d = 7 }; };
enum V { e = 8 };
int unrelated();
}
";

/// A generated program: `count` namespaces `n0`, `n1`, ... that take the
/// enumerators from `ext`, from each other and by using-directives.
struct Generator {
    random: Random,
    source: String,
    /// The declarations that a session can remove or add.
    items: Vec<String>,
    count: usize,
    own: Vec<[bool; 5]>,
    directives: Vec<Vec<usize>>,
    global: [bool; 5],
    functions: usize,
    /// The `k` of an `outer::n<k>` declared before `::n<k>`. A session means
    /// the first one by `n<k>`.
    twin: Option<usize>,
}

impl Generator {
    fn new(mut random: Random) -> Self {
        let count = 3 + random.below(3);
        let items = ["int unrelated", "enum V", "!e = 8", "struct S", "enum class E"];
        Self {
            random,
            source: PRELUDE.to_owned(),
            items: items.map(str::to_owned).to_vec(),
            count,
            own: vec![[false; 5]; count],
            directives: vec![vec![]; count],
            global: [false; 5],
            functions: 0,
            twin: None,
        }
    }

    fn item(&mut self, text: &str) {
        let k = self.source.matches(text).count();
        self.source.push_str(text);
        self.source.push('\n');
        self.items.push(format!("{text}@{k}"));
    }

    fn visible(&self, ns: usize, name: usize) -> bool {
        let (mut seen, mut todo) = (vec![], vec![ns]);
        while let Some(at) = todo.pop() {
            if seen.contains(&at) {
                continue;
            }
            seen.push(at);
            if self.own[at][name] {
                return true;
            }
            todo.extend(&self.directives[at]);
        }
        false
    }

    fn member(&mut self, ns: usize, hot: usize) {
        let name = if self.random.percent(65) { hot } else { self.random.below(5) };
        match self.random.below(10) {
            0..=3 => {
                self.item(DIRECT[name]);
                self.own[ns][name] = true;
            }
            4 if !self.own[ns][0] && !self.own[ns][1] => {
                self.item("using enum ext::E;");
                self.own[ns][0] = true;
                self.own[ns][1] = true;
            }
            5 | 6 if ns > 0 => {
                let from = self.random.below(ns);
                if self.visible(from, name) {
                    self.item(&format!("using n{from}::{};", NAMES[name]));
                    self.own[ns][name] = true;
                }
            }
            _ if ns > 0 => {
                let from = self.random.below(ns);
                self.item(&format!("using namespace n{from};"));
                self.directives[ns].push(from);
            }
            _ => {}
        }
    }

    fn opening(&mut self, ns: usize, hot: usize) {
        writeln!(self.source, "namespace n{ns} {{").unwrap();
        let linkage = self.random.percent(10);
        if linkage {
            self.source.push_str("extern \"C++\" {\n");
        }
        for _ in 0..=self.random.below(3) {
            self.member(ns, hot);
        }
        let tag = format!("struct {} {{}};", NAMES[hot]);
        if self.random.percent(12) && self.own[ns][hot] && !self.source.contains(&tag) {
            self.item(&tag);
        }
        if linkage {
            self.source.push_str("}\n");
        }
        if self.random.percent(60) && self.visible(ns, hot) && !self.global[hot] {
            let k = self.functions;
            writeln!(self.source, "inline int g{k}() {{ return int({}); }}", NAMES[hot]).unwrap();
            self.functions += 1;
        }
        self.source.push_str("}\n");
    }

    fn user(&mut self, ns: usize, x: usize) {
        let (k, name) = (self.functions, NAMES[x]);
        let text = match self.random.below(8) {
            0 => format!("template <class T> int h{k}(T t) {{ return n{ns}::{name}(t); }}"),
            1 => format!("int u{k}() {{ using n{ns}::{name}; return int({name}); }}"),
            2 if !self.global[x] => format!(
                "int u{k}() {{ using namespace n{ns}; using namespace n{}; return int({name}); }}",
                self.random.below(self.count)
            ),
            _ => format!("int u{k}() {{ return int(n{ns}::{name}); }}"),
        };
        self.source.push_str(&text);
        self.source.push('\n');
        self.functions += 1;
    }

    fn program(&mut self) {
        if self.random.percent(40) {
            let k = self.random.below(self.count);
            writeln!(self.source, "namespace outer {{ namespace n{k} {{ int in_outer(); }} }}")
                .unwrap();
            self.twin = Some(k);
        }
        if self.random.percent(25) {
            let name = self.random.below(5);
            self.item(DIRECT[name]);
            self.global[name] = true;
        }
        let hot = self.random.below(5);
        for round in 0..2 {
            for ns in 0..self.count {
                if round == 0 || self.random.percent(25) {
                    self.opening(ns, hot);
                }
            }
            for ns in 0..self.count {
                for name in 0..5 {
                    if self.visible(ns, name)
                        && self.random.percent(if name == hot { 85 } else { 30 })
                    {
                        self.user(ns, name);
                    }
                }
            }
        }
    }

    fn session(&mut self) -> String {
        let count = self.count;
        let mut out: Vec<String> = Vec::new();
        let fresh = self.random.below(3);
        for k in 0..fresh {
            let parent = if self.random.percent(80) {
                "::".to_owned()
            } else {
                format!("n{}", self.random.below(count))
            };
            out.push(format!("new {parent} fresh{k}"));
        }
        // Renames, re-homes, or both in one session.
        let renames = [100, 0, 60][self.random.below(3)];
        // The twin and a renamed namespace can meet at the path of `::n<k>`.
        let meeting = self.twin.filter(|_| renames == 60 && self.random.percent(60));
        for ns in 0..count {
            if meeting == Some(ns) {
                out.push(format!("rehome n{ns} ::"));
                continue;
            }
            if !self.random.percent(65) {
                continue;
            }
            if let Some(twin) = meeting
                && self.random.percent(30)
            {
                out.push(format!("rename n{ns} n{twin}"));
            } else if self.random.percent(renames) {
                let to = match self.random.below(10) {
                    0 => "merged".to_owned(),
                    1 => format!("n{}", self.random.below(count)),
                    2 => format!("w::y{ns}"),
                    _ => format!("y{ns}"),
                };
                out.push(format!("rename n{ns} {to}"));
            } else {
                let to = match self.random.below(4) {
                    0 => "ext".to_owned(),
                    1 => format!("n{}", self.random.below(count)),
                    k if k - 2 < fresh => format!("N{}", k - 2),
                    _ => continue,
                };
                out.push(format!("rehome n{ns} {to}"));
            }
        }
        if !self.random.percent(12) {
            for _ in 0..=self.random.below(3) {
                let item = self.items[self.random.below(self.items.len())].clone();
                let kind = self.random.below(4);
                if kind <= 2 {
                    out.push(format!("remove {item}"));
                }
                if kind >= 2 {
                    let to = if fresh > 0 {
                        "N0".to_owned()
                    } else {
                        format!("n{}", self.random.below(count))
                    };
                    out.push(format!("add {to} {item}"));
                }
            }
        }
        out.join("; ")
    }
}

/// In a session with `remove` or `add` entries, every generated row through a
/// `using`-declaration of a scoped or class-scope enumerator refuses with
/// `NotNamespaceMember` or `QualifierUnstable`. A row with no other route
/// refuses with the second one exactly when the routes recorded before the
/// first unmoved one reach two namespaces.
#[test]
fn wp5642_random_sessions_give_no_owner_and_keep_the_disagreement() {
    let number = |name: &str, default: u64| {
        std::env::var(name).map_or(default, |text| text.parse().unwrap())
    };
    let programs = number("KILN_WP5642_PROGRAMS", 40);
    let seed = number("KILN_WP5642_SEED", 1);
    let mut all = Seen::default();
    for i in 0..programs {
        let mut random = Random(seed.wrapping_mul(1_000_003).wrapping_add(i));
        for _ in 0..4 {
            random.below(2);
        }
        let mut generator = Generator::new(random);
        generator.program();
        let sessions: Vec<String> = (0..14).map(|_| generator.session()).collect();
        let compat = if i % 2 == 0 { "19" } else { "22" };
        writeln!(all.dump, "=== r{i}\n{}---\n.{}", generator.source, sessions.join("\n.")).unwrap();
        match check_program(&format!("r{i}"), compat, &generator.source, &sessions) {
            Some(one) => {
                all.unstable += one.unstable;
                all.no_member += one.no_member;
                all.dump += &one.dump;
            }
            None => all.ill_formed += 1,
        }
    }
    if let Ok(file) = std::env::var("KILN_WP5642_DUMP") {
        std::fs::write(file, &all.dump).unwrap();
    }
    println!(
        "{programs} programs of seed {seed}, {} ill-formed: {} rows unstable, {} no member",
        all.ill_formed, all.unstable, all.no_member
    );
    assert!(all.ill_formed * 10 < usize::try_from(programs).unwrap() + 10);
    assert!(all.unstable > 0 && all.no_member > all.unstable);
}
