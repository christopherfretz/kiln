//! Every place a qualified name can find its declarations in, against every
//! destination and every map. The edited unit is written by a function of the
//! program alone and parsed: what kiln finds there judges each answer.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use kiln_ast::DeclId;
use kiln_ast::decl::DeclKind;
use kiln_ast::names::DeclName;
use kiln_driver::{UnkeyableReason, decl_identity_key_or_reason, definition_candidate_row};
use kiln_source::Span;

use super::{
    DeclIdentityMove, DeclIdentityMoveError, FrontEnd, FrontEndOptions, NamespaceRename,
    run_front_end, scratch,
};

/// Namespace paths are written `legacy/in/^v1`: `^` marks an inline
/// namespace, `~` is the unnamed one, "" the global one.
fn segments(path: &str) -> impl Iterator<Item = &str> {
    path.split('/').filter(|s| !s.is_empty())
}

fn plain(path: &str) -> String {
    path.replace('^', "")
}

fn under(path: &str, root: &str) -> bool {
    let (path, root) = (plain(path), plain(root));
    root.is_empty() || path == root || path.starts_with(&format!("{root}/"))
}

fn join(parent: &str, name: &str) -> String {
    if parent.is_empty() { name.to_owned() } else { format!("{parent}/{name}") }
}

fn prefixes(path: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in segments(path) {
        out.push(join(out.last().map_or("", String::as_str), s));
    }
    out
}

fn qualifier(path: &str) -> String {
    segments(path).filter(|s| *s != "~").fold("::".into(), |q, s| q + &plain(s) + "::")
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum What {
    Open,
    /// A function template `k`, told from every other by its number.
    Function,
    Enumerator,
    /// `using ns::k;` and the declarations it names.
    Using(String, Vec<usize>),
    Directive(String),
    /// A function template of this name whose signature names `k`.
    Reader(&'static str),
}

#[derive(Clone, Debug)]
struct Item {
    id: usize,
    ns: String,
    what: What,
}

/// A unit, what a map selects of it, and the namespace the readers ask.
#[derive(Clone, Debug)]
struct Program {
    items: Vec<Item>,
    asked: String,
    from: String,
    to: String,
    selected: Vec<String>,
    listed: Vec<usize>,
    stays: Vec<usize>,
}

/// How the edited unit spells the qualifier of the readers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spelling {
    Own,
    Mapped,
    /// Through an alias, which follows a selected namespace.
    Alias,
}

impl Program {
    fn mapped(&self, path: &str) -> String {
        assert!(under(path, &self.from));
        let rest = segments(path).skip(segments(&self.from).count());
        rest.fold(plain(&self.to), |to, s| join(&to, s))
    }

    fn selects(&self, ns: &str) -> bool {
        self.selected.iter().any(|s| under(ns, s))
    }

    fn moves(&self, id: usize) -> bool {
        let item = self.items.iter().find(|i| i.id == id).unwrap();
        match item.what {
            What::Open | What::Directive(_) => self.selects(&item.ns),
            _ => !self.stays.contains(&id) && (self.listed.contains(&id) || self.selects(&item.ns)),
        }
    }

    /// A using-declaration beside which all it names lands: no unit can
    /// have it, and the name finds the same declarations without it.
    fn redundant(&self, i: &Item) -> bool {
        let at =
            |i: &Item| plain(&if self.moves(i.id) { self.mapped(&i.ns) } else { i.ns.clone() });
        matches!(&i.what, What::Using(_, targets) if targets.iter().all(|t| {
            self.items.iter().any(|other| other.id == *t && at(other) == at(i))
        }))
    }

    fn landing(&self, ns: &str) -> String {
        if self.selects(ns) { self.mapped(ns) } else { ns.to_owned() }
    }

    /// The namespaces of the unit in the order they are opened.
    fn namespaces(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for p in self.items.iter().flat_map(|i| prefixes(&i.ns)) {
            if !out.contains(&p) {
                out.push(p);
            }
        }
        out
    }

    /// `path` of the edited unit with its inline marks: a namespace that
    /// exists there keeps what it is, a new one takes what it was.
    fn decorated(&self, path: &str) -> String {
        let all = self.namespaces();
        let mut out = String::new();
        for p in prefixes(&plain(path)) {
            let at = |n: &&String| plain(n) == p;
            let lands = |n: &&String| under(n, &self.from) && plain(&self.mapped(n)) == p;
            let model = (all.iter().filter(|n| !self.selects(n)).find(at))
                .or_else(|| all.iter().filter(|n| self.selects(n)).find(lands))
                .or_else(|| all.iter().find(at))
                .or_else(|| all.iter().find(lands));
            let model = model.unwrap_or(&p);
            let mark = if segments(model).last().unwrap().starts_with('^') { "^" } else { "" };
            out = join(&out, &format!("{mark}{}", segments(&p).last().unwrap()));
        }
        out
    }

    /// The unit with the map applied, as a program with the reverse map.
    fn edited(&self, spelling: Spelling) -> Program {
        let mut items = Vec::new();
        for (n, ns) in self.namespaces().iter().enumerate() {
            let ns = self.decorated(&self.landing(ns));
            items.push(Item { id: 1000 + n, ns, what: What::Open });
        }
        for i in self.items.iter().filter(|i| i.what != What::Open && !self.redundant(i)) {
            let ns = if self.moves(i.id) { self.mapped(&i.ns) } else { i.ns.clone() };
            let what = match &i.what {
                What::Directive(to) => What::Directive(self.decorated(&self.landing(to))),
                What::Using(ns, targets) => {
                    let moves = under(ns, &self.from) && targets.iter().all(|&t| self.moves(t));
                    let ns = if moves { self.mapped(ns) } else { ns.clone() };
                    What::Using(self.decorated(&ns), targets.clone())
                }
                other => other.clone(),
            };
            items.push(Item { id: i.id, ns: self.decorated(&ns), what });
        }
        // A namespace that landed in none moves back whole.
        let all = self.namespaces();
        let stays: BTreeSet<String> =
            all.iter().filter(|n| !self.selects(n)).map(|n| plain(n)).collect();
        let selected: Vec<String> = all
            .iter()
            .filter(|n| self.selects(n))
            .map(|n| self.mapped(n))
            .filter(|n| !stays.contains(&plain(n)) && !n.contains('~'))
            .collect();
        let whole = |ns: &str| selected.iter().any(|s| under(ns, s));
        let listed = items
            .iter()
            .filter(|i| !matches!(i.what, What::Open | What::Directive(_)))
            .filter(|i| self.moves(i.id) && !whole(&i.ns))
            .map(|i| i.id)
            .collect();
        let asked = match spelling {
            Spelling::Own => self.asked.clone(),
            Spelling::Mapped => self.mapped(&self.asked),
            Spelling::Alias => self.landing(&self.asked),
        };
        Program {
            items,
            asked: self.decorated(&asked),
            from: self.to.clone(),
            to: self.from.clone(),
            selected,
            listed,
            stays: Vec::new(),
        }
    }

    /// The text, and the item on each of its lines.
    fn text(&self, alias: bool) -> (String, Vec<usize>) {
        let (mut text, mut lines) = ("template <int> struct tag;\n".to_owned(), vec![usize::MAX]);
        let mut open = BTreeSet::new();
        let block = |ns: &str, body: &str| {
            let mut line = String::new();
            for s in segments(ns) {
                let (inline, s) = s.strip_prefix('^').map_or(("", s), |s| ("inline ", s));
                match s {
                    "~" => line += "namespace { ",
                    s => write!(line, "{inline}namespace {s} {{ ").unwrap(),
                }
            }
            line + body + &" }".repeat(segments(ns).count()) + "\n"
        };
        let mut aliased = false;
        for i in &self.items {
            for p in prefixes(&i.ns) {
                if open.insert(plain(&p)) {
                    text += &block(&p, "");
                    lines.push(usize::MAX);
                }
            }
            let body = match &i.what {
                What::Open => continue,
                What::Function => format!("template <class T> int k(T, ::tag<{}>);", i.id),
                What::Enumerator => format!("enum E{} {{ k }};", i.id),
                What::Using(ns, _) => format!("using {}k;", qualifier(ns)),
                What::Directive(ns) => {
                    format!("using namespace {};", qualifier(ns).trim_end_matches(':'))
                }
                What::Reader(name) => {
                    let mut q = qualifier(&self.asked);
                    if alias {
                        if !aliased {
                            writeln!(text, "namespace al = {};", q.trim_end_matches(':')).unwrap();
                            lines.push(usize::MAX);
                            aliased = true;
                        }
                        "al::".clone_into(&mut q);
                    }
                    format!("template <class T> auto {name}(T t) -> decltype({q}k(t));")
                }
            };
            text += &block(&i.ns, &body);
            lines.push(i.id);
        }
        (text, lines)
    }

    fn readers(&self) -> Vec<(usize, &'static str)> {
        let name = |i: &Item| if let What::Reader(n) = i.what { Some((i.id, n)) } else { None };
        self.items.iter().filter_map(name).collect()
    }
}

/// The declarations a reader finds: the item each is written in, and the one
/// a using-declaration names by it.
type Found = BTreeSet<(usize, usize)>;

struct Unit<'a, 'b, 'c> {
    fe: &'a FrontEnd<'b, 'c>,
    text: &'a str,
    lines: &'a [usize],
}

impl Unit<'_, '_, '_> {
    fn item(&self, d: DeclId) -> usize {
        let (_, at) = self.fe.sm.offset_of(self.fe.ast.decls.get(d).loc()).unwrap();
        self.lines[self.text[..at as usize].matches('\n').count()]
    }

    fn decl(&self, id: usize) -> DeclId {
        let ast = self.fe.ast;
        ast.decls
            .ids()
            .find(|&d| {
                matches!(
                    ast.decls.get(d).kind(),
                    DeclKind::FunctionTemplate | DeclKind::Enum | DeclKind::Using
                ) && self.item(d) == id
            })
            .unwrap()
    }

    fn found(&self, name: &str) -> Option<Found> {
        let ast = self.fe.ast;
        let start = self.text.find(&format!(" {name}(T t)"))?;
        let at = u32::try_from(start + self.text[start..].find("k(t)")?).unwrap();
        let file = self.fe.main_file.unwrap();
        let span = Span { lo: self.fe.sm.loc(file, at), hi: self.fe.sm.loc(file, at + 1) };
        let row = definition_candidate_row(ast, span).ok()??;
        let set = ast.written_refs.found_at_definition(row)?;
        Some(set.decls.iter().map(|f| (self.item(f.found), self.item(f.decl))).collect())
    }

    fn namespace(&self, path: &str) -> DeclId {
        let ast = self.fe.ast;
        segments(&plain(path)).fold(ast.tu, |ns, s| {
            let name = DeclName::ident(ast.symbols().get(s).unwrap());
            let found = ast.lookup_local(ns, name);
            let d = found.iter_with_inline().find(|&(_, inline)| !inline).unwrap().0;
            ast.first(d)
        })
    }
}

fn read<T: Send>(
    path: &Path,
    (text, lines): &(String, Vec<usize>),
    compat: u8,
    visit: impl FnOnce(&Unit<'_, '_, '_>) -> T + Send,
) -> Option<T> {
    std::fs::write(path, text).unwrap();
    let args = [
        "-std=c++20".into(),
        "-fsyntax-only".into(),
        format!("-fclang-compat={compat}"),
        path.display().to_string(),
    ];
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    let r = run_front_end("kiln++", &args, opts, |fe| visit(&Unit { fe, text, lines })).unwrap();
    (r.errors == 0).then_some(r.value).flatten()
}

type Answer = Result<Box<[u8]>, String>;

/// The key of every reader under the map, as a plan or as a bare rename.
fn answers(u: &Unit<'_, '_, '_>, p: &Program, bare: bool) -> Result<Vec<Answer>, String> {
    let (from, to) = (plain(&p.from), plain(&p.to));
    let from: Vec<&str> = segments(&from).collect();
    let to: Vec<&str> = segments(&to).collect();
    let rename = NamespaceRename { from: &from, to: &to };
    let (ast, sm) = (u.fe.ast, u.fe.sm);
    let readers = p.readers().into_iter().map(|(id, _)| u.decl(id));
    if bare {
        return Ok(readers
            .map(|d| {
                decl_identity_key_or_reason(ast, sm, d, Some(rename)).map_err(|e| match e {
                    UnkeyableReason::UndecidedQualifier { .. } => "undecided".into(),
                    e => format!("{e:?}"),
                })
            })
            .collect());
    }
    let mut moved: Vec<DeclId> = p.selected.iter().map(|n| u.namespace(n)).collect();
    moved.extend(p.listed.iter().map(|&id| u.decl(id)));
    let stays: Vec<DeclId> = p.stays.iter().map(|&id| u.decl(id)).collect();
    let plan = DeclIdentityMove::with_stays(ast, sm, rename, &moved, &stays, &[])
        .map_err(|e| format!("{e:?}"))?;
    Ok(readers
        .map(|d| {
            plan.declaration_key(d).map_err(|e| match e {
                DeclIdentityMoveError::UndecidedQualifier { .. } => "undecided".into(),
                e => format!("{e:?}"),
            })
        })
        .collect())
}

/// What each reader of an edited unit finds, and its key there.
type Edited = Vec<(Box<[u8]>, Option<Found>)>;

fn parse_edited(path: &Path, p: &Program, spelling: Spelling, compat: u8) -> Option<Edited> {
    let text = p.edited(spelling).text(spelling == Spelling::Alias);
    read(path, &text, compat, |u| {
        p.readers()
            .into_iter()
            .map(|(id, name)| {
                let key = decl_identity_key_or_reason(u.fe.ast, u.fe.sm, u.decl(id), None);
                (key.unwrap(), u.found(name))
            })
            .collect()
    })
}

/// Why a refused reader may have an edited unit that finds the same: a
/// property of the program, never of the answer.
fn lost_class(p: &Program) -> Option<char> {
    let lands =
        |i: &Item| plain(&p.decorated(&if p.moves(i.id) { p.mapped(&i.ns) } else { i.ns.clone() }));
    let all = p.namespaces();
    let exists = |path: &str| all.iter().any(|n| !p.selects(n) && plain(n) == path);
    let named = |i: &&Item| matches!(i.what, What::Function | What::Enumerator | What::Using(..));
    // The end of the unit is read, not the point of use.
    let first = p.items.iter().position(|i| matches!(i.what, What::Reader(_)));
    if p.items[first.unwrap()..].iter().any(|i| named(&i)) {
        return Some('E');
    }
    // A using-directive that stays nominates a namespace that moves.
    if p.items
        .iter()
        .any(|i| matches!(&i.what, What::Directive(to) if !p.selects(&i.ns) && p.selects(to)))
    {
        return Some('D');
    }
    // A member is listed out of an inline namespace that stays, and no
    // namespace is there at the destination.
    if p.items.iter().filter(named).any(|i| {
        i.ns.rsplit('/').next().unwrap().starts_with('^')
            && !p.selects(&i.ns)
            && p.moves(i.id)
            && !exists(&lands(i))
    }) {
        return Some('I');
    }
    // What a using-declaration names lands beside it.
    if p.items.iter().any(|i| {
        matches!(&i.what, What::Using(_, targets) if targets.iter().any(|&t| {
            let t = p.items.iter().find(|i| i.id == t).unwrap();
            p.moves(t.id) != p.moves(i.id) && lands(t) == lands(i)
        }))
    }) {
        return Some('U');
    }
    // A member hides what a using-directive or an unnamed namespace reaches;
    // the rule reads both, and by which of the two a name is reached.
    let e = p.edited(Spelling::Own);
    let mut paths = vec![p.asked.clone()];
    paths.extend(
        p.items
            .iter()
            .filter_map(|i| if let What::Using(ns, _) = &i.what { Some(ns.clone()) } else { None }),
    );
    let mapped = paths.iter().filter(|n| under(n, &p.from)).map(|n| p.decorated(&p.mapped(n)));
    let paths: Vec<String> = mapped.chain(paths.iter().cloned()).collect();
    let routes = |items: &[Item], path: &String| {
        let member = |i: &&Item| {
            under(&i.ns, path)
                && segments(&i.ns).skip(segments(path).count()).all(|s| s.starts_with('^'))
        };
        let unnamed = |i: &Item| named(&i) && i.ns.contains('~') && under(&i.ns, path);
        let directive = |i: &Item| matches!(i.what, What::Directive(_));
        (
            items.iter().filter(member).any(|i| named(&i)),
            items.iter().filter(member).any(directive) || items.iter().any(unnamed),
        )
    };
    let all: Vec<_> =
        paths.iter().flat_map(|n| [routes(&p.items, n), routes(&e.items, n)]).collect();
    (all.iter().any(|r| r.0) && all.iter().any(|r| r.1)).then_some('H')
}

/// What was found, by whatever way.
fn entities(found: Option<&Found>) -> Option<BTreeSet<usize>> {
    found.map(|f| f.iter().map(|f| f.1).collect())
}

/// The counts of the grid, by letter.
type Counts = BTreeMap<char, usize>;

/// The letter for one map of one program; `src` is that program parsed.
///
/// k kept, m mapped, e the key names one entity, p no such plan, n the bare
/// rename meets a name of the destination, x a key with no well-formed
/// edited spelling, r refused. An uppercase letter is
/// a refusal although an edited unit finds the same.
fn judge(
    tag: &str,
    p: &Program,
    src: &[Option<Found>],
    answers: &Result<Vec<Answer>, String>,
    edited: &[(Spelling, Option<Edited>)],
) -> char {
    let Ok(answers) = answers else { return 'p' };
    let mut letters = BTreeSet::new();
    for (n, answer) in answers.iter().enumerate() {
        let units: Vec<_> = edited
            .iter()
            .filter_map(|(s, unit)| unit.as_ref().map(|unit| (*s, &unit[n].0, &unit[n].1)))
            .collect();
        let context = || format!("{tag} reader {n}\n{}", p.text(false).0);
        letters.insert(match answer {
            Ok(key) => {
                let equal: Vec<_> = units.iter().filter(|u| u.1 == key).collect();
                for (spelling, _, found) in &equal {
                    let text = p.edited(*spelling).text(*spelling == Spelling::Alias).0;
                    assert!(*found == &src[n], "false equal: {}\n{spelling:?}\n{text}", context());
                }
                let has = |s| equal.iter().any(|u| u.0 == s);
                match (has(Spelling::Own), has(Spelling::Mapped)) {
                    (true, true) => 'e',
                    (true, false) => 'k',
                    (false, true) => 'm',
                    // Even an accepted plan can give an ill-formed edited unit.
                    _ if units.is_empty() => 'x',
                    _ => {
                        let own = p.edited(Spelling::Own).text(false).0;
                        panic!("no edited unit: {}\n{own}", context())
                    }
                }
            }
            Err(why) if why == "undecided" => {
                if units.iter().any(|u| entities(u.2.as_ref()) == entities(src[n].as_ref())) {
                    let own = || p.edited(Spelling::Own).text(false).0;
                    lost_class(p).unwrap_or_else(|| panic!("lost equal: {}\n{}", context(), own()))
                } else {
                    'r'
                }
            }
            Err(why) if why == "RenameCollision" => 'n',
            Err(why) => panic!("{why}: {}", context()),
        });
    }
    assert_eq!(letters.len(), 1, "{tag}: {letters:?}\n{}", p.text(false).0);
    letters.pop_first().unwrap()
}

fn cells(
    path: &Path,
    tag: &str,
    maps: &[(&'static str, Program)],
    compat: u8,
    back: bool,
    out: &mut Vec<(String, char)>,
) {
    let sources = [false, true].map(|alias| {
        let text = maps[0].1.text(alias);
        if alias && maps[0].1.asked.is_empty() {
            return None;
        }
        let got = read(path, &text, compat, |u| {
            let found: Vec<_> = maps[0].1.readers().iter().map(|(_, name)| u.found(name)).collect();
            let answers: Vec<_> = maps
                .iter()
                .map(|(map, p)| {
                    let plan = answers(u, p, false);
                    let bare = (*map == "whole").then(|| answers(u, p, true));
                    (plan, bare)
                })
                .collect();
            (found, answers)
        });
        Some(got.unwrap_or_else(|| panic!("bad input: {tag}\n{}", text.0)))
    });
    let [Some((found, all)), through_alias] = sources else { unreachable!() };
    if let Some((_, through_alias)) = through_alias {
        assert_eq!(all, through_alias, "{tag}: an alias names its namespace");
    }
    for ((map, p), (plan, bare)) in maps.iter().zip(&all) {
        let mut spellings = vec![Spelling::Own];
        if under(&p.asked, &p.from) {
            spellings.push(Spelling::Mapped);
        }
        if !p.asked.is_empty() {
            spellings.push(Spelling::Alias);
        }
        let edited: Vec<_> =
            spellings.into_iter().map(|s| (s, parse_edited(path, p, s, compat))).collect();
        let tag = format!("{tag} {map}");
        let letter = judge(&tag, p, &found, plan, &edited);
        if let Some(bare) = bare {
            let bare_letter = judge(&format!("{tag} bare"), p, &found, bare, &edited);
            assert!([letter, 'n'].contains(&bare_letter) || letter == 'p', "{tag} {bare_letter}");
            out.push((format!("{} bare", tag.rsplit_once(' ').unwrap().0), bare_letter));
        }
        let turn = match letter {
            'k' => Spelling::Own,
            'm' => Spelling::Mapped,
            _ => Spelling::Alias,
        };
        if back && turn != Spelling::Alias && *map != "empty" {
            cells(path, &tag, &[("back", p.edited(turn))], compat, false, out);
        }
        out.push((tag, letter));
    }
}

type Place = (&'static str, &'static str, &'static [(&'static str, &'static str)]);

/// Where the source has the declarations of `k`: the namespace asked, and
/// what is there; `*` stands for every overload.
const PLACES: &[Place] = &[
    ("direct", "legacy/in", &[("legacy/in", "*")]),
    ("inline", "legacy/in", &[("legacy/in/^v1", "*")]),
    ("unnamed", "legacy/in", &[("legacy/in/~", "*")]),
    ("sibling", "legacy/in", &[("legacy/lib", "*"), ("legacy/in", "directive legacy/lib")]),
    ("outside", "legacy/in", &[("out", "*"), ("legacy/in", "directive out")]),
    ("use-sibling", "legacy/in", &[("legacy/lib", "*"), ("legacy/in", "using legacy/lib")]),
    ("use-outside", "legacy/in", &[("out", "*"), ("legacy/in", "using out")]),
    ("enumerator", "legacy/in", &[("legacy/in", "enum")]),
    (
        "both",
        "legacy/in",
        &[("legacy/lib", "*"), ("legacy/in", "directive legacy/lib"), ("legacy/in", "one")],
    ),
    ("staying-directive", "u", &[("legacy/in", "*"), ("u", "directive legacy/in")]),
    ("staying-using", "u", &[("legacy/in", "*"), ("u", "using legacy/in")]),
    ("global-directive", "", &[("legacy/in", "*"), ("", "directive legacy/in")]),
    ("above", "legacy", &[("legacy/^v1", "*")]),
    ("late", "legacy/in", &[("legacy/in", "one"), ("", "readers"), ("legacy/in", "one")]),
    ("arrives", "acme/in", &[("legacy/in", "*")]),
    ("arrives-inline", "acme/in", &[("legacy/in/^v1", "*")]),
    ("held", "acme/in", &[("legacy/in", "*"), ("acme/in", "using legacy/in")]),
];

/// What the destination of `legacy::in` holds.
const THERE: [(&str, &[(&str, &str)]); 10] = [
    ("none", &[]),
    ("empty", &[("acme/in", "open")]),
    ("direct", &[("acme/in", "one")]),
    ("inline", &[("acme/in/^v1", "one")]),
    ("unnamed", &[("acme/in/~", "one")]),
    ("directive", &[("acme/dl", "one"), ("acme/in", "directive acme/dl")]),
    ("using", &[("out2", "one"), ("acme/in", "using out2")]),
    ("plain-v1", &[("acme/in/v1", "one")]),
    ("empty-v1", &[("acme/in/^v1", "open")]),
    ("routed-v1", &[("acme/in/v1", "open"), ("acme/in", "directive acme/in/v1")]),
];

fn build(asked: &str, parts: &[(&str, &str)], overloads: usize, from: &str, to: &str) -> Program {
    let mut items: Vec<Item> = Vec::new();
    let mut add = |ns: &str, what: What| {
        let id = items.len();
        items.push(Item { id, ns: ns.to_owned(), what });
        id
    };
    let mut there: Vec<(String, usize)> = Vec::new();
    let mut read = false;
    let end = [("", "readers")];
    for &(ns, part) in parts.iter().chain(&end) {
        match part.split_once(' ') {
            Some(("directive", to)) => _ = add(ns, What::Directive(to.into())),
            Some((_, to)) => {
                let targets = there.iter().filter(|(n, _)| n == to).map(|t| t.1).collect();
                add(ns, What::Using(to.into(), targets));
            }
            None if part == "open" => _ = add(ns, What::Open),
            None if part == "enum" => _ = add(ns, What::Enumerator),
            None if part == "readers" => {
                if !std::mem::replace(&mut read, true) {
                    add(from, What::Reader("f"));
                    add("user", What::Reader("g"));
                }
            }
            None => {
                for _ in 0..if part == "*" { overloads } else { 1 } {
                    there.push((ns.to_owned(), add(ns, What::Function)));
                }
            }
        }
    }
    Program {
        items,
        asked: asked.into(),
        from: from.into(),
        to: to.into(),
        selected: Vec::new(),
        listed: Vec::new(),
        stays: Vec::new(),
    }
}

/// Every map of `p`: the bare rename goes with the whole plan.
fn maps(p: &Program) -> Vec<(&'static str, Program)> {
    let listable = |i: &&Item| {
        under(&i.ns, &p.from)
            && !i.ns.contains('~')
            && matches!(i.what, What::Function | What::Enumerator | What::Using(..))
    };
    let names: Vec<usize> = p.items.iter().filter(listable).map(|i| i.id).collect();
    let f = p.items.iter().find(|i| i.what == What::Reader("f") && under(&i.ns, &p.from));
    let with = |selected: Vec<String>, listed: &[usize], stays: &[usize]| {
        let mut listed = listed.to_vec();
        if selected != [p.from.clone()] {
            listed.extend(f.map(|f| f.id));
        }
        Program { selected, listed, stays: stays.to_vec(), ..p.clone() }
    };
    let whole = || vec![p.from.clone()];
    let mut out = vec![("empty", p.clone()), ("whole", with(whole(), &[], &[]))];
    if let [one, more @ ..] = &names[..] {
        out.push(("all-stay", with(whole(), &[], &names)));
        out.push(("list", with(Vec::new(), &names, &[])));
        if !more.is_empty() {
            out.push(("one-stays", with(whole(), &[], &[*one])));
            out.push(("list-one", with(Vec::new(), &[*one], &[])));
            out.push(("list-rest", with(Vec::new(), more, &[])));
        }
    }
    let inline = p.items.iter().find(|i| i.ns.ends_with("/^v1") && under(&i.ns, &p.from));
    if let Some(i) = inline.filter(|i| i.ns != p.from) {
        out.push(("list-inline", with(vec![i.ns.clone()], &[], &[])));
    }
    out
}

/// The programs of the grid: a row, a column, the program.
fn programs() -> Vec<(String, &'static str, Program)> {
    let mut out = Vec::new();
    for &(place, asked, parts) in PLACES {
        for overloads in [1, 2] {
            let fixed = !parts.iter().any(|p| p.1 == "*");
            if fixed && overloads == 2 {
                continue;
            }
            for (there, more) in THERE {
                if place.starts_with("arrives")
                    && ["none", "empty", "plain-v1", "empty-v1", "routed-v1"].contains(&there)
                    || overloads == 1 && !fixed && !["none", "direct"].contains(&there)
                {
                    continue;
                }
                let parts = [more, parts].concat();
                let program = build(asked, &parts, overloads, "legacy", "acme");
                out.push((format!("{place} {overloads}"), there, program));
            }
        }
    }
    // The source is an inline namespace.
    for (asked, name) in [("legacy", "from"), ("acme", "to"), ("legacy/^v1", "itself")] {
        for (there, more) in [
            ("none", &[("acme", "open")][..]),
            ("direct", &[("acme", "one")]),
            ("inline", &[("acme/^v1", "one")]),
        ] {
            if asked == "acme" && there == "none" {
                continue;
            }
            let parts = [more, &[("legacy/^v1", "*")]].concat();
            let program = build(asked, &parts, 2, "legacy/^v1", "acme/v1");
            out.push((format!("inline-source {name}"), there, program));
        }
    }
    // One of the two paths lies under the other.
    for (row, asked, from, to, more) in [
        ("into-itself in", "legacy/in", "legacy", "legacy/x", &[][..]),
        ("into-itself held", "legacy/in", "legacy", "legacy/x", &[("legacy/x/in", "one")]),
        ("into-itself x", "legacy/x/in", "legacy", "legacy/x", &[("legacy/x/in", "one")]),
        ("out-of-itself in", "acme/d/in", "acme/d", "acme", &[]),
        ("out-of-itself held", "acme/d/in", "acme/d", "acme", &[("acme/in", "one")]),
        ("out-of-itself up", "acme/in", "acme/d", "acme", &[("acme/in", "one")]),
    ] {
        let source = join(from, "in");
        let parts = [more, &[(source.as_str(), "*")]].concat();
        out.push((format!("nested {row}"), "none", build(asked, &parts, 2, from, to)));
    }
    out
}

pub(super) fn sources() -> Vec<String> {
    programs().iter().map(|(_, _, p)| p.text(false).0).collect()
}

/// Each line gives the level, the place of the source, the overloads there,
/// the map and the letters of [`judge`] in the order of [`THERE`] (the rows
/// of an inline source and of nested paths have fewer). A row ending in
/// `back` runs the answered cells of its map back on their edited units.
#[test]
fn qualifier_grid() {
    let dir = scratch("wp6908-grid");
    let start = std::time::Instant::now();
    let programs = programs();
    let columns: &[&str] = &THERE.map(|t| t.0);
    let work = std::sync::Mutex::new(programs.iter().enumerate());
    let results = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for thread in 0..4 {
            let (work, results, dir) = (&work, &results, &dir);
            s.spawn(move || {
                let path = dir.join(format!("unit{thread}.cpp"));
                loop {
                    let next = work.lock().unwrap().next();
                    let Some((n, (row, there, p))) = next else { break };
                    for compat in [22, 19] {
                        // Level 19 takes one destination of each place.
                        if compat == 19 && n % columns.len() != 2 {
                            continue;
                        }
                        let mut out = Vec::new();
                        cells(&path, &format!("{compat} {row}"), &maps(p), compat, true, &mut out);
                        results.lock().unwrap().push((*there, out));
                    }
                }
            });
        }
    });
    let mut rows = BTreeMap::<String, Vec<char>>::new();
    let mut counts = Counts::new();
    for (there, out) in results.into_inner().unwrap() {
        let column = columns.iter().position(|c| *c == there).unwrap();
        for (tag, letter) in out {
            let row = rows.entry(tag).or_insert_with(|| vec!['.'; columns.len()]);
            assert_eq!(std::mem::replace(&mut row[column], letter), '.');
            *counts.entry(letter).or_default() += 1;
        }
    }
    let mut table = String::new();
    for (row, letters) in rows {
        writeln!(table, "{row:<44} {}", letters.iter().collect::<String>()).unwrap();
    }
    write!(table, "cells {}", counts.values().sum::<usize>()).unwrap();
    for (letter, count) in counts {
        write!(table, " {letter} {count}").unwrap();
    }
    table.push('\n');
    eprintln!("qualifier grid {:?}", start.elapsed());
    if table != include_str!("qualifier_grid.txt") {
        let path = dir.join("qualifier_grid.txt");
        std::fs::write(&path, &table).unwrap();
        panic!("the table differs, see {}\n{table}", path.display());
    }
}
