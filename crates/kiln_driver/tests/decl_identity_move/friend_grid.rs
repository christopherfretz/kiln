//! [temp.pre], [temp.friend], [temp.expl.spec]. Generate the original
//! and the edited program from the same nesting. The text determines
//! whether the friend can move on its own, before either parse exists.

use super::{
    DeclId, DeclIdentityMove as Move, DeclIdentityMoveError as Error, FrontEnd, RENAME,
    decl_identity_key, lookup, parse, scratch,
};
use kiln_ast::decl::DeclKind;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Form {
    Body,
    Defaulted,
    Deleted,
    Template,
    Declaration,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Use {
    None,
    Object,
    Call,
    Instantiate,
    Extern,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Scope {
    Plain,
    Inline,
    Unnamed,
}

struct Chain {
    text: String,
    ty: String,
    bound: bool,
    depth: usize,
    explicit: bool,
}

impl Chain {
    fn new(label: &str) -> Self {
        let (text, ty, bound, depth) = match label {
            "P" => ("struct A { HERE };", "A", false, 1),
            "T" => ("template<class T> struct A { HERE };", "A<int>", true, 1),
            "F" => (
                "template<class T> struct A; template<class T> struct A { HERE };",
                "A<int>",
                true,
                1,
            ),
            "PS" => (
                "template<class T> struct A {}; template<class T> struct A<T*> { HERE };",
                "A<int*>",
                true,
                1,
            ),
            "XS" => (
                "template<class T> struct A {}; template<> struct A<int> { HERE };",
                "A<int>",
                false,
                1,
            ),
            "O1" => (
                "template<class T> struct A { struct B; }; template<class T> struct A<T>::B { HERE };",
                "A<int>::B",
                true,
                2,
            ),
            "O2" => (
                "template<class T> struct A { struct B; }; template<> struct A<int>::B { HERE };",
                "A<int>::B",
                false,
                2,
            ),
            "O3" => (
                "template<class T> struct A { template<class U> struct B; }; template<> template<class U> struct A<int>::B { HERE };",
                "A<int>::B<int>",
                true,
                2,
            ),
            "O4" => (
                "template<class T> struct A { template<class U> struct B {}; }; template<> template<> struct A<int>::B<int> { HERE };",
                "A<int>::B<int>",
                false,
                3,
            ),
            "O5" => (
                "template<class T> struct A { template<class U> struct B {}; template<> struct B<int> { struct C; }; }; struct A<char>::B<int>::C { HERE };",
                "A<char>::B<int>::C",
                false,
                3,
            ),
            _ => unreachable!(),
        };
        Self { text: text.into(), ty: ty.into(), bound, depth, explicit: label == "XS" }
    }

    fn nest(mut self, inner: &str) -> Self {
        let (name, param) = if self.depth == 1 { ("B", "U") } else { ("C", "V") };
        let member = match inner {
            "MC" => format!("struct {name} {{ HERE }};"),
            "MT" => format!("template<class {param}> struct {name} {{ HERE }};"),
            "XC" => format!(
                "template<class {param}> struct {name} {{}}; template<> struct {name}<int> {{ HERE }};"
            ),
            _ => unreachable!(),
        };
        self.bound |= inner == "MT";
        self.depth += 1;
        self.text = self.text.replace("HERE", &member);
        write!(self.ty, "::{name}").unwrap();
        if inner != "MC" {
            self.ty.push_str("<int>");
        }
        self
    }
}

#[derive(Clone, Copy)]
struct Case<'a> {
    chain: &'a Chain,
    form: Form,
    usage: Use,
    scope: Scope,
}

fn ns(moved: bool) -> &'static str {
    if moved { "acme" } else { "legacy" }
}

impl Case<'_> {
    fn function(self, ty: &str, inside: bool) -> String {
        let f = if inside { "friend " } else { "" };
        match self.form {
            Form::Body => format!("{f}int g({ty}) {{return 1;}}"),
            Form::Template => format!("template<class Z> {f}int g({ty}, Z) {{return 2;}}"),
            // Only a friend definition can default this comparison. The
            // separate function has the same signature with a body.
            Form::Defaulted => {
                let body = if inside { "= default;" } else { "{ return true; }" };
                format!("{f}bool operator==(const {ty}&, const {ty}&) {body}")
            }
            Form::Deleted => format!("{f}int g({ty}) = delete;"),
            Form::Declaration => "friend int g(Tag);".to_owned(),
        }
    }

    fn wrap(self, moved: bool, text: &str) -> String {
        let inner = match self.scope {
            Scope::Plain => text.to_owned(),
            Scope::Inline => format!("inline namespace v {{ {text} }}"),
            Scope::Unnamed => format!("namespace {{ {text} }}"),
        };
        format!("namespace {} {{ {inner} }}", ns(moved))
    }

    fn program(self, [class, friend, keep]: [bool; 3]) -> String {
        let ty = format!("{}::{}", ns(class), self.chain.ty);
        let short = self.chain.ty.rsplit("::").next().unwrap().split('<').next().unwrap();
        let together = class == friend;
        // Preserve the redeclaration inside each instantiation when
        // the namespace definition and the class part company.
        let inside = if self.form == Form::Declaration && !together {
            let path = if self.scope == Scope::Inline { "v::" } else { "" };
            format!("friend int ::{}::{path}g(Tag);", ns(friend))
        } else if together {
            self.function(short, true)
        } else {
            String::new()
        };
        let mut text = String::new();
        // The opening around the original members remains on keep's side
        // even when both the class and its friend leave it empty.
        if self.scope == Scope::Inline && together && keep != class {
            text.push_str(&self.wrap(keep, ""));
        }
        if self.form == Form::Declaration {
            text.push_str("struct Tag {}; ");
            text.push_str(&self.wrap(friend, "int g(Tag);"));
        }
        text.push_str(&self.wrap(class, &self.chain.text.replace("HERE", &inside)));
        if !together && self.form != Form::Declaration {
            text.push_str(&self.wrap(friend, &self.function(&ty, false)));
        }
        if self.form == Form::Declaration {
            text.push_str(&self.wrap(friend, "int g(Tag) {return 3;}"));
        }
        write!(text, "namespace {} {{ inline int keep() {{return 0;}} }}", ns(keep)).unwrap();
        if matches!(self.usage, Use::Instantiate | Use::Extern) {
            let prefix = if self.usage == Use::Extern { "extern " } else { "" };
            let outer = self.chain.ty.split("::").next().unwrap();
            write!(text, " {prefix}template struct {}::{outer};", ns(class)).unwrap();
        }
        let qualifier = if together { String::new() } else { format!("{}::", ns(friend)) };
        let call = match self.form {
            Form::Body => format!("{qualifier}g(arg)"),
            Form::Template => format!("{qualifier}g(arg,1)"),
            Form::Defaulted if together => "arg == arg".into(),
            Form::Defaulted => format!("{qualifier}operator==(arg, arg)"),
            Form::Deleted => "sizeof(arg)".to_owned(),
            Form::Declaration => format!("{}::g(Tag{{}}) + sizeof(arg)", ns(friend)),
        };
        match self.usage {
            Use::None => {}
            Use::Object => write!(text, " {ty} object;").unwrap(),
            _ => write!(text, " int use(typename {ty} arg) {{ return {call}; }}").unwrap(),
        }
        text
    }
}

type Key = Box<[u8]>;
#[derive(PartialEq, Eq)]
struct Keys {
    entities: Vec<Key>,
    scopes: Vec<Key>,
}

fn keys(fe: &FrontEnd<'_, '_>, plan: Option<&Move<'_>>) -> Keys {
    let ast = fe.ast;
    let mut keys = Keys { entities: Vec::new(), scopes: Vec::new() };
    for d in ast.decls.ids() {
        let key = match plan {
            Some(m) => m.declaration_key(d).ok(),
            None => decl_identity_key(ast, fe.sm, d, None),
        };
        if let Some(key) = key {
            if ast.decls.get(d).kind() == DeclKind::Namespace {
                keys.scopes.push(key);
            } else {
                keys.entities.push(key);
            }
        }
    }
    keys.entities.sort_unstable();
    keys.scopes.sort_unstable();
    keys
}

// Each opening has a key. Splitting the namespace can create or remove
// openings. Derive exactly the paths still needed by the three pieces
// from their target sides, including the inline namespace around A and g.
fn split_scopes(fe: &FrontEnd<'_, '_>, scope: Scope) -> Vec<Key> {
    let ast = fe.ast;
    let top = lookup(ast, ast.tu, "legacy");
    // Preserve namespaces outside the generated tree, e.g. std.
    let mut paths = ast
        .decls
        .ids()
        .filter(|&d| {
            ast.decls.get(d).kind() == DeclKind::Namespace
                && ast.first(d) != ast.first(top)
                && ast.semantic_parent(d).map(|x| ast.first(x)) != Some(ast.first(top))
        })
        .filter_map(|d| decl_identity_key(ast, fe.sm, d, None))
        .collect::<Vec<_>>();
    let mut add = |d, moved| {
        paths.push(
            decl_identity_key(ast, fe.sm, d, if moved { Some(RENAME) } else { None }).unwrap(),
        );
    };
    for side in [false, true] {
        add(top, side);
        if scope == Scope::Inline {
            add(lookup(ast, top, "v"), side);
        }
    }
    paths.sort_unstable();
    paths.dedup();
    paths
}

fn friends(fe: &FrontEnd<'_, '_>, form: Form) -> Vec<DeclId> {
    let a = fe.ast;
    a.decls
        .ids()
        .filter(|&d| {
            let node = a.decls.get(d);
            // A specialization of g itself follows its primary.
            let named = if form == Form::Defaulted {
                node.name().as_operator().is_some()
            } else {
                node.name().as_ident() == a.symbols().get("g")
            };
            named
                && matches!(node.kind(), DeclKind::Function | DeclKind::FunctionTemplate)
                && a.spec_info(d).is_none()
        })
        .collect()
}

#[derive(Default)]
struct Counts {
    programs: usize,
    comparisons: usize,
    splits: usize,
    empty_inline: usize,
    refusals: usize,
    unmatched_friends: usize,
}

fn grid_owner(a: &kiln_ast::Ast) -> DeclId {
    a.decls
        .ids()
        .find(|&d| {
            a.decls.get(d).name().as_ident() == a.symbols().get("A")
                && matches!(a.decls.get(d).kind(), DeclKind::ClassTemplate | DeclKind::CXXRecord)
        })
        .unwrap()
}

fn edited_keys(path: &Path, c: Case<'_>, side: [bool; 3]) -> Option<Keys> {
    let after = c.program(side);
    let report = super::parse_report(path, &after, 22, |fe| keys(fe, None));
    // A qualified friend declaration cannot name the other
    // unnamed namespace. Count just this error on split edits.
    if let Some(error) = report.first_error {
        assert!(
            c.scope == Scope::Unnamed && c.form == Form::Declaration && side[0] != side[1],
            "{after} {error:?}"
        );
        assert_eq!(error.id, Some(kiln_diag::DiagId::sema_friend_def_no_match), "{after}");
        return None;
    }
    assert_eq!(report.errors, 0, "{after}");
    let mut plain = report.value.unwrap();
    if side != [side[0]; 3] {
        plain.scopes.dedup();
    }
    Some(plain)
}

fn check(path: &Path, c: Case<'_>, counts: &mut Counts) {
    let before = c.program([false; 3]);
    let (out, original, refusals) = parse(path, &before, 22, |fe| {
        let a = fe.ast;
        let ns = lookup(a, a.tu, "legacy");
        let owner = grid_owner(a);
        let fs = friends(fe, c.form);
        assert!(!fs.is_empty(), "{before}");
        let mut out = Vec::new();
        let mut refusals = 0;
        if c.scope != Scope::Unnamed && c.chain.explicit {
            let spec = a
                .decls
                .ids()
                .find(|&d| {
                    a.spec_info(d).is_some() && a.decls.get(d).name() == a.decls.get(owner).name()
                })
                .unwrap();
            assert!(matches!(
                Move::new(a, fe.sm, RENAME, &[spec], &[]),
                Err(Error::SpecializationWithoutTemplate(_))
            ));
            assert!(matches!(
                super::with_stays_checked(fe, RENAME, &[ns], &[spec], &[]),
                Err(Error::StayIsSpecialization(_))
            ));
            refusals += 2;
        }
        let mut select = |d, stay: bool, side: [bool; 3]| {
            let plan = if stay {
                super::with_stays_checked(fe, RENAME, &[ns], &[d], &[])
            } else {
                Move::new(a, fe.sm, RENAME, &[d], &[])
            };
            if c.scope == Scope::Unnamed && d != ns && !stay {
                assert!(matches!(plan, Err(Error::InvalidSelection(_))), "{before}");
                refusals += 1;
                return;
            }
            let plan = plan.unwrap_or_else(|e| panic!("{before} {d:?} {stay} {e:?}"));
            let mut actual = keys(fe, Some(&plan));
            if side != [side[0]; 3] {
                let paths = split_scopes(fe, c.scope);
                assert!(
                    actual.scopes.iter().all(|key| paths.contains(key)),
                    "{before} {d:?} {stay}"
                );
                actual.scopes = paths;
            }
            out.push((side, actual, d, stay));
        };
        let declared = c.form == Form::Declaration;
        for stay in [false, true] {
            select(owner, stay, [!stay, if declared { stay } else { !stay }, stay]);
            for &d in &fs {
                let tied = c.chain.bound && !declared;
                select(d, stay, [stay, if tied { stay } else { !stay }, stay]);
            }
        }
        select(ns, false, [true; 3]);
        (out, keys(fe, None), refusals)
    });
    counts.programs += 1;
    counts.refusals += refusals;
    // Parse each distinct edit once, after releasing the source tree.
    let mut cache = BTreeMap::from([([false; 3], Some(original))]);
    for (side, actual, d, stay) in out {
        let expected = cache.entry(side).or_insert_with(|| edited_keys(path, c, side));
        let Some(expected) = expected else {
            counts.unmatched_friends += 1;
            continue;
        };
        counts.comparisons += 1;
        counts.splits += usize::from(side != [side[0]; 3]);
        counts.empty_inline +=
            usize::from(c.scope == Scope::Inline && side[0] == side[1] && side[0] != side[2]);
        if actual != *expected {
            let after = c.program(side);
            panic!(
                "{before} -> {after}, {d:?} stay={stay}, {} vs {} keys, scopes equal={} first unequal {:?}",
                actual.entities.len(),
                expected.entities.len(),
                actual.scopes == expected.scopes,
                actual.entities.iter().zip(&expected.entities).position(|(x, y)| x != y)
            );
        }
    }
}

fn grid(outer: &str, expected_splits: usize, unmatched_friends: usize) {
    let dir = scratch(&format!("move-grid-{outer}"));
    let path = dir.join("g.cpp");
    let mut chains = vec![(outer.to_owned(), Chain::new(outer))];
    for i in ["MC", "MT", "XC"] {
        chains.push((format!("{outer}-{i}"), Chain::new(outer).nest(i)));
        for j in ["MC", "MT", "XC"] {
            chains.push((format!("{outer}-{i}-{j}"), Chain::new(outer).nest(i).nest(j)));
        }
    }
    if outer == "T" {
        for label in ["F", "O1", "O2", "O3", "O4", "O5"] {
            chains.push((label.to_owned(), Chain::new(label)));
        }
        for label in ["O2", "O3"] {
            chains.push((format!("{label}-MC"), Chain::new(label).nest("MC")));
        }
    }
    // Each chain is tested at every applicable use site. Deleted
    // functions use the class without calling the function.
    let mut counts = Counts::default();
    for (label, chain) in &chains {
        for form in [Form::Body, Form::Defaulted, Form::Deleted, Form::Template, Form::Declaration]
        {
            if chain.depth == 3 && !matches!(form, Form::Body | Form::Deleted) {
                continue;
            }
            for scope in [Scope::Plain, Scope::Inline, Scope::Unnamed] {
                if (scope == Scope::Inline && chain.depth != 1)
                    || (scope == Scope::Unnamed
                        && chain.depth != 1
                        && !matches!(label.as_str(), "T-MC" | "P-MC" | "XS-MC"))
                {
                    continue;
                }
                for usage in [Use::None, Use::Object, Use::Call, Use::Instantiate, Use::Extern] {
                    let basic = matches!(usage, Use::None | Use::Call);
                    if !basic && (chain.depth == 3 || scope != Scope::Plain || !chain.bound) {
                        continue;
                    }
                    if scope == Scope::Inline && usage != Use::Call {
                        continue;
                    }
                    if matches!(usage, Use::Instantiate | Use::Extern)
                        && !matches!(label.split('-').next(), Some("T" | "F" | "PS" | "O1"))
                    {
                        continue;
                    }
                    let case = Case { chain, form, usage, scope };
                    check(&path, case, &mut counts);
                }
            }
        }
    }
    eprintln!(
        "{outer}: {} programs, {} comparisons, {} splits, {} refusals",
        counts.programs, counts.comparisons, counts.splits, counts.refusals
    );
    assert_eq!(counts.splits, expected_splits);
    assert_eq!(counts.unmatched_friends, unmatched_friends);
    eprintln!("{outer}: {} splits leaving an empty inline namespace", counts.empty_inline);
    assert_eq!(counts.empty_inline, if outer == "T" { 16 } else { 8 });
}

#[test]
fn plain() {
    grid("P", 374, 16);
}

#[test]
fn template() {
    grid("T", 820, 27);
}

#[test]
fn partial() {
    grid("PS", 450, 9);
}

#[test]
fn explicit() {
    grid("XS", 374, 16);
}

#[test]
fn a_local_class_cannot_define_a_friend() {
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};
    let dir = scratch("move-local-friend");
    let path = dir.join("local.cpp");
    let text = "template<class T> void f() { struct L { friend int g(L) { return 1; } }; }";
    std::fs::write(&path, text).unwrap();
    for compat in [22, 19] {
        let args = [
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
            format!("-fclang-compat={compat}"),
            path.display().to_string(),
        ];
        let r = run_front_end("kiln++", &args, FrontEndOptions::default(), |_| ()).unwrap();
        assert_eq!(r.errors, 1);
        let error = r.first_error.unwrap();
        assert!(format!("{:?}", error.id).contains("sema_no_matching_local_friend"), "{error:?}");
    }
}
