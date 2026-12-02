//! Throwaway measurement harness (not committed): drives kiln's
//! counterfactual namespace lookup view (spec/ast.md §4.3.1) over one real
//! translation unit and tallies answered vs refused queries.
//!
//! usage: llvmtally --dir D --file F --out O [--sanity N] [--cap N] -- <compile args>
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use kiln_ast::Ast;
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::ids::DeclId;
use kiln_ast::names::{DeclName, DeclNameView};
use kiln_ast::ns_lookup::{
    NewNs, NsCounterfactual, NsHeld, NsHow, NsLookup, NsRef, NsUsingSet, NsViewError,
    lookup_in_namespace, ns_closure, resolve_ns_path, view_tally,
};
use kiln_ast::written_refs::{QualLink, RefRole};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_source::symbol::{Interner, Symbol};
use kiln_source::{FileId, Loc, Overlay, SourceManager};

struct Args {
    dir: PathBuf,
    file: PathBuf,
    out: PathBuf,
    sanity: usize,
    cap: usize,
    cl: Vec<String>,
}

fn args() -> Args {
    let mut a = std::env::args().skip(1);
    let (mut dir, mut file, mut out) = (None, None, None);
    let (mut sanity, mut cap) = (0usize, 300usize);
    let mut cl = Vec::new();
    while let Some(x) = a.next() {
        match x.as_str() {
            "--dir" => dir = a.next().map(PathBuf::from),
            "--file" => file = a.next().map(PathBuf::from),
            "--out" => out = a.next().map(PathBuf::from),
            "--sanity" => sanity = a.next().unwrap().parse().unwrap(),
            "--cap" => cap = a.next().unwrap().parse().unwrap(),
            "--" => {
                cl = a.collect();
                break;
            }
            _ => panic!("unknown arg {x}"),
        }
    }
    Args { dir: dir.unwrap(), file: file.unwrap(), out: out.unwrap(), sanity, cap, cl }
}

/// Fixed-seed generator (xorshift).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn json_map(m: &BTreeMap<String, u64>) -> String {
    let v: Vec<String> = m.iter().map(|(k, n)| format!("{}:{n}", esc(k))).collect();
    format!("{{{}}}", v.join(","))
}

/// Context for one parsed unit.
struct Cx<'r> {
    ast: &'r Ast,
    sm: &'r SourceManager,
    i: &'r Interner,
    main: FileId,
}

fn is_ns(k: DeclKind) -> bool {
    matches!(k, DeclKind::Namespace | DeclKind::TranslationUnit)
}

impl Cx<'_> {
    fn kind(&self, d: DeclId) -> DeclKind {
        self.ast.decls.get(d).kind()
    }
    fn name_s(&self, n: DeclName) -> String {
        self.ast.names.simple_spelling(n, self.i).unwrap_or_else(|| "?".into())
    }
    fn dname(&self, d: DeclId) -> String {
        let n = self.name_s(self.ast.decls.get(d).name());
        if n.is_empty() { "(anon)".into() } else { n }
    }
    fn file_line(&self, d: DeclId) -> String {
        match self.sm.line_col(self.ast.decls.get(d).loc()) {
            Some(lc) => {
                let f = self.sm.file_name(lc.file);
                let f = f.rsplit_once("/llvm/").map_or(f, |(_, t)| t);
                format!("{f}:{}", lc.line)
            }
            None => "?".into(),
        }
    }
    fn in_main(&self, l: Loc) -> bool {
        self.sm.line_col(l).is_some_and(|lc| lc.file == self.main)
    }
    /// The namespace `d` is a member of (first declaration), past
    /// linkage blocks; `None` when not a namespace.
    fn sem_ns(&self, d: DeclId) -> Option<DeclId> {
        let c = self.ast.decls.get(d).ctx()?;
        let c = self.ast.primary_context(self.ast.redecl_context(c));
        is_ns(self.kind(c)).then_some(c)
    }
    /// Written at namespace scope (lexically).
    fn at_ns_scope(&self, d: DeclId) -> bool {
        self.ast
            .decls
            .lexical_ctx(d)
            .is_some_and(|c| is_ns(self.kind(self.ast.redecl_context(c))))
    }
    /// Innermost enclosing namespace of decl `d` (semantic walk).
    fn enclosing_ns(&self, mut d: DeclId) -> DeclId {
        for _ in 0..256 {
            let k = self.kind(d);
            if is_ns(k) {
                return self.ast.first(d);
            }
            match self.ast.decls.get(d).ctx() {
                Some(c) => d = c,
                None => break,
            }
        }
        self.ast.tu
    }
    fn parent_ns(&self, n: DeclId) -> Option<DeclId> {
        if n == self.ast.tu {
            return None;
        }
        let c = self.ast.decls.get(n).ctx()?;
        Some(self.ast.primary_context(self.ast.redecl_context(c)))
    }
    fn ns_path(&self, n: DeclId) -> String {
        let mut parts = Vec::new();
        let mut cur = self.ast.first(n);
        for _ in 0..256 {
            if cur == self.ast.tu {
                break;
            }
            let d = self.ast.decls.get(cur);
            parts.push(if d.name().is_empty() { String::new() } else { self.dname(cur) });
            match self.parent_ns(cur) {
                Some(p) => cur = self.ast.first(p),
                None => break,
            }
        }
        parts.reverse();
        parts.join("::")
    }
    fn nsref_s(&self, r: NsRef, cf: &NsCounterfactual<'_>) -> String {
        match r {
            NsRef::Real(d) => {
                if self.ast.first(d) == self.ast.tu {
                    return "::".into();
                }
                let p = self.ns_path(d);
                p.split("::").map(|c| if c.is_empty() { "(anon)" } else { c }).collect::<Vec<_>>().join("::")
            }
            NsRef::New(i) => {
                let n = cf.new_ns[i as usize];
                let parent = match n.parent {
                    NsRef::Real(d) => self.ns_path(d),
                    NsRef::New(_) => "new".into(),
                };
                let s = self.i.as_str(n.name);
                if parent.is_empty() { format!("{s}(new)") } else { format!("{parent}::{s}(new)") }
            }
        }
    }
    fn decl_text(&self, d: DeclId) -> String {
        let t = self.ast.decl_extent(d).filter(|e| e.full.is_valid()).and_then(|e| self.sm.span_text(e.full));
        match t {
            Some(t) => t.split_whitespace().collect::<Vec<_>>().join(" "),
            None => format!("{}#{:?}", self.dname(d), self.kind(d)),
        }
    }
}

/// A declaration group moved as one.
struct Group {
    ns: DeclId,
    name: DeclName,
    /// The group's representative declarations (one per entity).
    entities: Vec<DeclId>,
    /// Every namespace-scope declaration listed in add/remove, with the
    /// namespace each is a member of.
    decls: Vec<(DeclId, DeclId)>,
    kinds: String,
}

fn movable(k: DeclKind) -> bool {
    matches!(
        k,
        DeclKind::Function
            | DeclKind::CXXRecord
            | DeclKind::Enum
            | DeclKind::Var
            | DeclKind::Typedef
            | DeclKind::TypeAlias
            | DeclKind::ClassTemplate
            | DeclKind::FunctionTemplate
            | DeclKind::VarTemplate
            | DeclKind::TypeAliasTemplate
            | DeclKind::Concept
    )
}

fn groups(cx: &Cx<'_>) -> Vec<Group> {
    let ast = cx.ast;
    // Every namespace-scope lexical member, reachable from the TU.
    let mut all: Vec<DeclId> = Vec::new();
    let mut stack = vec![ast.tu];
    while let Some(c) = stack.pop() {
        for m in ast.members(c) {
            match cx.kind(m) {
                DeclKind::Namespace | DeclKind::LinkageSpec | DeclKind::Export => stack.push(m),
                _ => all.push(m),
            }
        }
    }
    all.sort_unstable();
    // Specializations by template (written ones at namespace scope).
    let mut specs: HashMap<DeclId, Vec<DeclId>> = HashMap::new();
    for &m in &all {
        if matches!(
            cx.kind(m),
            DeclKind::ClassTemplateSpecialization
                | DeclKind::ClassTemplatePartialSpecialization
                | DeclKind::VarTemplateSpecialization
                | DeclKind::VarTemplatePartialSpecialization
                | DeclKind::Function
        ) && let Some((_, si)) = ast.spec_info(m)
        {
            specs.entry(ast.first(si.template)).or_default().push(m);
        }
        if matches!(cx.kind(m), DeclKind::ClassTemplatePartialSpecialization) {
            // partials: find their template via partials_of below
        }
    }
    let mut by_key: BTreeMap<(DeclId, u32, u32), Group> = BTreeMap::new();
    let mut seen_entity: HashSet<DeclId> = HashSet::new();
    for &m in &all {
        let n = ast.decls.get(m);
        if !movable(n.kind()) || n.has(DeclFlags::IMPLICIT) || n.name().is_empty() {
            continue;
        }
        if !cx.in_main(n.loc()) {
            continue;
        }
        // A function template's pattern, a specialization: not its own group.
        if n.kind() == DeclKind::Function && ast.spec_info(m).is_some() {
            continue;
        }
        if matches!(n.kind(), DeclKind::Function | DeclKind::CXXRecord | DeclKind::Var | DeclKind::TypeAlias)
            && ast.described_template(m).is_some()
        {
            continue;
        }
        let Some(ns) = cx.sem_ns(m) else { continue };
        let first = ast.first(m);
        if !seen_entity.insert(first) {
            continue;
        }
        let name = n.name();
        let key = (ns, name_key(name).0, name_key(name).1);
        let g = by_key.entry(key).or_insert_with(|| Group {
            ns,
            name,
            entities: Vec::new(),
            decls: Vec::new(),
            kinds: String::new(),
        });
        g.entities.push(m);
        let k = format!("{:?}", n.kind());
        if !g.kinds.split('+').any(|x| x == k) {
            if !g.kinds.is_empty() {
                g.kinds.push('+');
            }
            g.kinds.push_str(&k);
        }
        let mut ds: Vec<DeclId> = ast.redecls_of(m).filter(|&r| cx.at_ns_scope(r)).collect();
        if let Some(sp) = specs.get(&first) {
            ds.extend(sp.iter().copied().filter(|&r| cx.at_ns_scope(r)));
        }
        if let Some(_ti) = ast.template_info(m) {
            for &pi in ast.templates.partials_of(first) {
                if let Some(p) = ast.templates.partial(pi) {
                    let pd = p.partial;
                    if cx.at_ns_scope(pd) && !ds.contains(&pd) {
                        ds.push(pd);
                    }
                }
            }
        }
        for r in ds {
            if let Some(rns) = cx.sem_ns(r)
                && !g.decls.contains(&(r, rns))
            {
                g.decls.push((r, rns));
            }
        }
    }
    by_key.into_values().filter(|g| !g.decls.is_empty()).collect()
}

fn name_key(n: DeclName) -> (u32, u32) {
    // DeclName is Copy + Hash; use its Debug as a stable key surrogate.
    let s = format!("{n:?}");
    let mut h: u64 = 1469598103934665603;
    for b in s.bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(1099511628211);
    }
    ((h >> 32) as u32, h as u32)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
enum QKind {
    Qualified,
    Unqualified,
}

#[derive(Clone)]
struct Query {
    ns: DeclId,
    name: DeclName,
    kind: QKind,
}

/// The lookup queries of the main file's written references.
fn queries(cx: &Cx<'_>) -> (Vec<Query>, Vec<(DeclId, Vec<Symbol>)>) {
    let ast = cx.ast;
    let wr = &ast.written_refs;
    let mut out: Vec<Query> = Vec::new();
    let mut seen: HashSet<(DeclId, (u32, u32))> = HashSet::new();
    let mut paths: Vec<(DeclId, Vec<Symbol>)> = Vec::new();
    let mut seen_paths: HashSet<(DeclId, Vec<Symbol>)> = HashSet::new();
    let ok_name = |n: DeclName| {
        matches!(ast.names.view(n), DeclNameView::Identifier(_) | DeclNameView::Operator(_))
    };
    let mut push = |ns: DeclId, name: DeclName, kind: QKind, out: &mut Vec<Query>| {
        let ns = ast.first(ns);
        if seen.insert((ns, name_key(name))) {
            out.push(Query { ns, name, kind });
        }
    };
    for (id, r) in wr.iter() {
        if !cx.in_main(r.range.lo) {
            continue;
        }
        if matches!(r.role, RefRole::Label | RefRole::Designator | RefRole::Member | RefRole::Redecl) {
            continue;
        }
        let Some(target) = r.found.or(r.entity) else { continue };
        let name = ast.decls.get(target).name();
        if !ok_name(name) {
            continue;
        }
        let tk = cx.kind(target);
        match r.qualifier.link() {
            QualLink::Global => push(ast.tu, name, QKind::Qualified, &mut out),
            QualLink::Entry(q) => {
                let qr = wr.get(q);
                if let Some(qe) = qr.entity.or(qr.found) {
                    let qk = cx.kind(qe);
                    if matches!(qk, DeclKind::Namespace | DeclKind::NamespaceAlias) {
                        // alias: query through the alias itself
                        let ns = if qk == DeclKind::Namespace { ast.first(qe) } else { qe };
                        push(ns, name, QKind::Qualified, &mut out);
                    }
                }
            }
            QualLink::None => {
                // Only names of namespace-scope entities.
                if cx.sem_ns(target).is_none() && tk != DeclKind::Namespace {
                    continue;
                }
                let start = r.enclosing.map_or(ast.tu, |e| cx.enclosing_ns(e));
                let mut cur = Some(start);
                for _ in 0..64 {
                    let Some(c) = cur else { break };
                    push(c, name, QKind::Unqualified, &mut out);
                    let plain = lookup_in_namespace(ast, NsRef::Real(c), name, &NsCounterfactual::NONE);
                    if plain.is_ok_and(|p| !p.is_empty()) {
                        break;
                    }
                    cur = cx.parent_ns(c);
                }
                if let Some(home) = cx.sem_ns(target) {
                    push(home, name, QKind::Unqualified, &mut out);
                }
            }
            QualLink::Specifier => {}
        }
        // resolve_ns_path: a namespace nested-name-specifier chain ending here.
        if r.role == RefRole::Nns && matches!(tk, DeclKind::Namespace | DeclKind::NamespaceAlias) {
            let mut syms = Vec::new();
            let mut cur = Some(id);
            let mut root = None;
            for _ in 0..32 {
                let Some(c) = cur else { break };
                let cr = wr.get(c);
                let Some(e) = cr.found.or(cr.entity) else { break };
                if !matches!(cx.kind(e), DeclKind::Namespace | DeclKind::NamespaceAlias) {
                    break;
                }
                match ast.names.view(ast.decls.get(e).name()) {
                    DeclNameView::Identifier(s) => syms.push(s),
                    _ => break,
                }
                match cr.qualifier.link() {
                    QualLink::Entry(p) => cur = Some(p),
                    QualLink::Global => {
                        root = Some(ast.tu);
                        cur = None;
                    }
                    QualLink::None => {
                        root = Some(r.enclosing.map_or(ast.tu, |e| cx.enclosing_ns(e)));
                        cur = None;
                    }
                    QualLink::Specifier => break,
                }
            }
            if let Some(mut root) = root {
                syms.reverse();
                // An unqualified first component: the innermost enclosing
                // namespace whose plain resolution finds the path.
                if matches!(wr.get(id).qualifier.link(), QualLink::None | QualLink::Entry(_)) && root != ast.tu {
                    let mut cur = Some(root);
                    for _ in 0..64 {
                        let Some(c) = cur else { break };
                        if matches!(resolve_ns_path(ast, &NsCounterfactual::NONE, NsRef::Real(c), &syms), Ok(Some(_))) {
                            root = c;
                            break;
                        }
                        cur = cx.parent_ns(c);
                    }
                }
                if seen_paths.insert((root, syms.clone())) {
                    paths.push((root, syms));
                }
            }
        }
    }
    (out, paths)
}

#[derive(Default)]
struct Tallies {
    /// outcome per api
    outcome: BTreeMap<String, u64>,
    /// primary rule per api: "api|rule"
    rule: BTreeMap<String, u64>,
    /// every rule met by a refusal
    rule_all: BTreeMap<String, u64>,
    /// "api|rule|blame-kind"
    blame: BTreeMap<String, u64>,
    /// "api|rule|err-variant"
    variant: BTreeMap<String, u64>,
    /// "api|rule|blame-in-move/other"
    blame_where: BTreeMap<String, u64>,
    /// "api|dest-kind|outcome"
    by_dest: BTreeMap<String, u64>,
    /// "api|qkind|outcome"
    by_qkind: BTreeMap<String, u64>,
    /// "api|move-kind|outcome"
    by_mkind: BTreeMap<String, u64>,
    /// "api|moved-name/other-name|outcome"
    by_rel: BTreeMap<String, u64>,
    /// "api|moved-name/other-name|rule"
    rule_rel: BTreeMap<String, u64>,
    /// "api|dest-kind|rule"
    rule_dest: BTreeMap<String, u64>,
    /// distinct (query, rule, blame) refusals
    uniq: HashSet<String>,
    examples: Vec<String>,
    ex_count: HashMap<String, usize>,
}

fn bump(m: &mut BTreeMap<String, u64>, k: String) {
    *m.entry(k).or_default() += 1;
}

fn blame_kind(cx: &Cx<'_>, d: DeclId) -> String {
    let n = cx.ast.decls.get(d);
    let k = n.kind();
    let mut s = format!("{k:?}");
    if k == DeclKind::Function && n.ctx().is_some_and(|c| !is_ns(cx.kind(cx.ast.redecl_context(c)))) {
        s.push_str("(non-ns)");
    }
    if let Some(lc) = cx.ast.decls.lexical_ctx(d)
        && matches!(cx.kind(lc), DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization)
        && matches!(k, DeclKind::Function | DeclKind::FunctionTemplate | DeclKind::CXXRecord | DeclKind::ClassTemplate)
    {
        s.push_str("(friend/nested)");
    }
    s
}

/// Ok answer classification.
fn classify(r: &NsLookup) -> &'static str {
    let not_recomputed = r.found.iter().any(|f| match &f.how {
        NsHow::UsingDecl(u) | NsHow::Directive { held: NsHeld::UsingDecl(u), .. } => {
            u.set == NsUsingSet::NotRecomputed
        }
        _ => false,
    });
    if not_recomputed {
        return "refused";
    }
    if r.found.is_empty() {
        return "notfound";
    }
    let mut homes: HashSet<NsRef> = HashSet::new();
    let mut directive = false;
    for f in &r.found {
        if let NsHow::Directive { path, .. } = &f.how {
            directive = true;
            if let Some(&last) = path.last() {
                homes.insert(last);
            }
        }
    }
    if directive && homes.len() > 1 { "ambiguous" } else { "ok" }
}

struct Move {
    group: usize,
    /// 'a' sibling, 'b' enclosing
    which: char,
    new_ns: Vec<NewNs>,
    dest: NsRef,
    dest_kind: &'static str,
}

/// Simplified canonical answer for the sanity check.
fn canon(cx: &Cx<'_>, r: &NsLookup, moved: &HashMap<DeclId, String>) -> Vec<String> {
    let ast = cx.ast;
    let place = |d: DeclId| -> String {
        if let Some(p) = moved.get(&d) {
            return p.clone();
        }
        cx.sem_ns(d).map_or("?".into(), |n| cx.ns_path(n))
    };
    let mut out = Vec::new();
    for f in &r.found {
        let NsRef::Real(d) = f.decl else {
            out.push("new-namespace".into());
            continue;
        };
        let ent = if cx.kind(d) == DeclKind::Namespace {
            format!("namespace {}", cx.ns_path(d))
        } else {
            let h = place(d);
            let mut texts: Vec<String> = ast
                .redecls_of(d)
                .filter(|&x| cx.at_ns_scope(x) && place(x) == h)
                .map(|x| cx.decl_text(x))
                .collect();
            texts.sort();
            format!("{h}:: [{}]", texts.join(" | "))
        };
        let path_s = |p: &[NsRef]| -> String {
            p.iter()
                .map(|&n| match n {
                    NsRef::Real(x) => cx.ns_path(x),
                    NsRef::New(_) => "new".into(),
                })
                .collect::<Vec<_>>()
                .join(",")
        };
        let held = |h: &NsHeld| match h {
            NsHeld::Own => "own".to_string(),
            NsHeld::Inline { via } => format!("inline({})", path_s(&[*via])),
            NsHeld::UsingDecl(u) => format!("using({})", path_s(&[u.at])),
        };
        let how = match &f.how {
            NsHow::Own => "own".into(),
            NsHow::Inline { via } => format!("inline({})", path_s(&[*via])),
            NsHow::UsingDecl(u) => held(&NsHeld::UsingDecl(*u)),
            NsHow::Directive { path, held: h, .. } => format!("dir[{}]/{}", path_s(path), held(h)),
        };
        out.push(format!("{ent} :: {how}"));
    }
    out.sort();
    out
}

struct SanityCase {
    src: String,
    /// namespace path components of the query namespace ("" = unnamed)
    qpath: Vec<String>,
    qname: String,
    view: Vec<String>,
    label: String,
}

/// Builds the moved main file for move `m` (in place: close the source
/// namespace, paste, reopen), or `None` when it cannot be spelled.
fn spell_move(cx: &Cx<'_>, g: &Group, m: &Move, text: &str) -> Option<String> {
    let NsRef::Real(dest) = m.dest else { return None };
    let src_ns = g.ns;
    if cx.parent_ns(src_ns).map(|p| cx.ast.first(p)) != Some(cx.ast.first(dest)) {
        return None;
    }
    // All declarations in the main file, lexically directly in the
    // namespace (no linkage block), and the opening not a nested
    // namespace definition.
    let ns_node = cx.ast.decls.get(src_ns);
    let inline_kw = cx
        .ast
        .decls
        .namespace(src_ns)
        .is_some_and(|n| n.flags & kiln_ast::decl::NamespaceData::INLINE != 0);
    let reopen = if ns_node.name().is_empty() {
        "namespace {".to_string()
    } else {
        format!("{}namespace {} {{", if inline_kw { "inline " } else { "" }, cx.dname(src_ns))
    };
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for &(d, _) in &g.decls {
        let lc = cx.ast.decls.lexical_ctx(d)?;
        if cx.kind(lc) != DeclKind::Namespace || cx.ast.first(lc) != cx.ast.first(src_ns) {
            return None;
        }
        let open = cx.ast.decl_extent(lc)?;
        let open_text = cx.sm.span_text(open.full)?;
        let head = open_text.split('{').next()?;
        if head.contains("::") {
            return None;
        }
        let e = cx.ast.decl_extent(d).filter(|e| e.full.is_valid())?;
        if cx.sm.is_macro_loc(e.full.lo) || cx.sm.is_macro_loc(e.full.hi) {
            return None;
        }
        let (f1, lo) = cx.sm.offset_of(e.full.lo)?;
        let (f2, hi) = cx.sm.offset_of(e.full.hi)?;
        if f1 != cx.main || f2 != cx.main {
            return None;
        }
        let t = &text.get(lo as usize..hi as usize)?;
        edits.push((lo as usize, hi as usize, format!("\n}}\n{t}\n;\n{reopen}\n")));
    }
    edits.sort_by(|a, b| b.0.cmp(&a.0));
    let mut s = text.to_owned();
    for (lo, hi, t) in edits {
        // the extent ends at the last token; swallow a following ';'
        let mut hi = hi;
        if s.as_bytes().get(hi) == Some(&b';') {
            hi += 1;
        }
        s.replace_range(lo..hi, &t);
    }
    Some(s)
}

fn ns_components(cx: &Cx<'_>, n: DeclId) -> Option<Vec<String>> {
    let p = cx.ns_path(n);
    if p.is_empty() {
        return Some(Vec::new());
    }
    Some(p.split("::").map(str::to_owned).collect())
}

fn run_unit(fe: &FrontEnd<'_, '_>, a: &Args, parse_ms: f64, errors: u32, text: &str) -> (String, Vec<SanityCase>) {
    let main = fe.main_file.expect("main file");
    let cx = Cx { ast: fe.ast, sm: fe.sm, i: fe.interner, main };
    let ast = cx.ast;
    let t0 = Instant::now();
    let gs = groups(&cx);
    let (qs, paths) = queries(&cx);
    let prep_ms = t0.elapsed().as_secs_f64() * 1e3;
    // Moves.
    let mut moves: Vec<Move> = Vec::new();
    let mut skipped_b_tu = 0u32;
    for (gi, g) in gs.iter().enumerate() {
        let c = g.ns;
        let cname = if c == ast.tu || ast.decls.get(c).name().is_empty() {
            String::new()
        } else {
            cx.dname(c)
        };
        // (a) new sibling.
        let parent = cx.parent_ns(c).unwrap_or(ast.tu);
        let sib = if c == ast.tu {
            "kiln_sib".to_string()
        } else if cname.is_empty() {
            "kiln_sib_anon".to_string()
        } else {
            format!("{cname}_kiln_sib")
        };
        moves.push(Move {
            group: gi,
            which: 'a',
            new_ns: vec![NewNs { parent: NsRef::Real(parent), name: fe.interner.intern(&sib), inline: false }],
            dest: NsRef::New(0),
            dest_kind: if c == ast.tu { "new-child-of-tu" } else { "new-sibling" },
        });
        // (b) enclosing.
        if c == ast.tu {
            skipped_b_tu += 1;
            continue;
        }
        if parent == ast.tu && !cname.is_empty() {
            moves.push(Move {
                group: gi,
                which: 'b',
                new_ns: vec![NewNs {
                    parent: NsRef::Real(ast.tu),
                    name: fe.interner.intern(&format!("{cname}2")),
                    inline: false,
                }],
                dest: NsRef::New(0),
                dest_kind: "new-top-level",
            });
        } else {
            moves.push(Move {
                group: gi,
                which: 'b',
                new_ns: Vec::new(),
                dest: NsRef::Real(parent),
                dest_kind: if parent == ast.tu { "enclosing-tu" } else { "enclosing-real" },
            });
        }
    }
    let total_moves = moves.len();
    let mut seed: u64 = 0x3848_5EED;
    for b in a.file.to_string_lossy().bytes() {
        seed = (seed ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
    }
    let mut rng = Rng(seed | 1);
    let capped = total_moves > a.cap;
    if capped {
        for i in (1..moves.len()).rev() {
            let j = rng.below(i + 1);
            moves.swap(i, j);
        }
        moves.truncate(a.cap);
    }
    let qns: Vec<DeclId> = {
        let mut v: Vec<DeclId> = qs.iter().map(|q| q.ns).collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    let mut t = Tallies::default();
    let mut setup_us: Vec<f64> = Vec::new();
    let mut query_us: Vec<f64> = Vec::new();
    let mut harness_err: BTreeMap<String, u64> = BTreeMap::new();
    let mut sanity_cands: Vec<(usize, usize)> = Vec::new();
    let mut oks: Vec<Option<Vec<String>>> = Vec::new();
    let mut sanity: Vec<SanityCase> = Vec::new();
    for (mi, m) in moves.iter().enumerate() {
        let g = &gs[m.group];
        let s0 = Instant::now();
        let add: Vec<(NsRef, DeclId)> = g.decls.iter().map(|&(d, _)| (m.dest, d)).collect();
        let remove: Vec<(NsRef, DeclId)> = g.decls.iter().map(|&(d, n)| (NsRef::Real(n), d)).collect();
        let cf = NsCounterfactual { new_ns: &m.new_ns, rehome_ns: &[], add: &add, remove: &remove };
        let setup = s0.elapsed().as_secs_f64() * 1e6;
        let moved_set: HashSet<DeclId> = g.decls.iter().map(|&(d, _)| d).collect();
        let move_label = format!(
            "{}{} [{}] -> {} ({})",
            { let n = cx.nsref_s(NsRef::Real(g.ns), &NsCounterfactual::NONE); if n == "::" { n } else { n + "::" } },
            cx.name_s(g.name),
            g.kinds,
            cx.nsref_s(m.dest, &cf),
            m.which
        );
        let mkind = g.kinds.clone();
        let q0 = Instant::now();
        let mut record = |api: &str,
                          qlabel: String,
                          qkind: Option<QKind>,
                          rel: bool,
                          res: Result<&'static str, NsViewError>,
                          used: Vec<(&'static str, u64)>,
                          t: &mut Tallies| {
            let outcome = match res {
                Ok(o) => o.to_string(),
                Err(NsViewError::Unanswerable(_)) => "refused".into(),
                Err(NsViewError::UsingNamesNothing(_)) => "ill-formed".into(),
                Err(e) => {
                    bump(&mut harness_err, format!("{api}|{e:?}").split('(').next().unwrap_or("").to_string());
                    "harness-error".into()
                }
            };
            bump(&mut t.outcome, format!("{api}|{outcome}"));
            bump(&mut t.by_dest, format!("{api}|{}|{outcome}", m.dest_kind));
            if let Some(k) = qkind {
                bump(&mut t.by_qkind, format!("{api}|{:?}|{outcome}", k));
            }
            for k in mkind.split('+') {
                bump(&mut t.by_mkind, format!("{api}|{k}|{outcome}"));
            }
            let rel_s = if rel { "moved-name" } else { "other-name" };
            bump(&mut t.by_rel, format!("{api}|{rel_s}|{outcome}"));
            if outcome != "refused" {
                return;
            }
            let rules: Vec<&'static str> =
                used.iter().filter(|(n, _)| n.starts_with('-')).map(|&(n, _)| n).collect();
            let primary = rules.first().copied().unwrap_or("structural");
            for r in &rules {
                bump(&mut t.rule_all, format!("{api}|{r}"));
            }
            if rules.is_empty() {
                bump(&mut t.rule_all, format!("{api}|structural"));
            }
            bump(&mut t.rule, format!("{api}|{primary}"));
            bump(&mut t.rule_rel, format!("{api}|{rel_s}|{primary}"));
            bump(&mut t.rule_dest, format!("{api}|{}|{primary}", m.dest_kind));
            let bidx = match res {
                Err(NsViewError::Unanswerable(d)) => d.index() as i64,
                _ => -1,
            };
            t.uniq.insert(format!("{api}|{primary}|{qlabel}|{bidx}"));
            let (variant, blame) = match res {
                Err(NsViewError::Unanswerable(d)) => ("Unanswerable", Some(d)),
                _ => ("NotRecomputed", None),
            };
            bump(&mut t.variant, format!("{api}|{primary}|{variant}"));
            if let Some(b) = blame {
                bump(&mut t.blame, format!("{api}|{primary}|{}", blame_kind(&cx, b)));
                let wh = if moved_set.contains(&b) {
                    "moved-decl"
                } else if cx.in_main(ast.decls.get(b).loc()) {
                    "other-main-file"
                } else {
                    "other-header"
                };
                bump(&mut t.blame_where, format!("{api}|{primary}|{wh}"));
                let key = format!("{api}|{primary}");
                let n = t.ex_count.entry(key).or_default();
                if *n < 3 {
                    *n += 1;
                    t.examples.push(format!(
                        "{{\"api\":{},\"rule\":{},\"rules\":{},\"move\":{},\"query\":{},\"blame\":{},\"blame_kind\":{},\"at\":{}}}",
                        esc(api),
                        esc(primary),
                        esc(&rules.join(",")),
                        esc(&move_label),
                        esc(&qlabel),
                        esc(&cx.dname(b)),
                        esc(&blame_kind(&cx, b)),
                        esc(&cx.file_line(b))
                    ));
                }
            }
        };
        for (qi, q) in qs.iter().enumerate() {
            view_tally();
            let r = lookup_in_namespace(ast, NsRef::Real(q.ns), q.name, &cf);
            let used = view_tally();
            let res = r.as_ref().map(classify).map_err(|e| *e);
            let qns_s = cx.nsref_s(NsRef::Real(q.ns), &cf);
            let qlabel = if qns_s == "::" { format!("::{}", cx.name_s(q.name)) } else { format!("{qns_s}::{}", cx.name_s(q.name)) };
            if res == Ok("ok")
                && m.which == 'b'
                && m.new_ns.is_empty()
                && (q.name == g.name)
            {
                sanity_cands.push((mi, qi));
                let mut moved_place: HashMap<DeclId, String> = HashMap::new();
                if let NsRef::Real(dn) = m.dest {
                    for &(d, _) in &g.decls {
                        moved_place.insert(d, cx.ns_path(dn));
                    }
                }
                oks.push(Some(canon(&cx, r.as_ref().unwrap(), &moved_place)));
            }
            record("lookup_in_namespace", qlabel, Some(q.kind), q.name == g.name, res, used, &mut t);
        }
        for (root, syms) in &paths {
            view_tally();
            let r = resolve_ns_path(ast, &cf, NsRef::Real(*root), syms);
            let used = view_tally();
            let res = r.map(|o| if o.is_some() { "ok" } else { "notfound" });
            let ql = format!(
                "{}::{}",
                cx.nsref_s(NsRef::Real(*root), &cf),
                syms.iter().map(|s| fe.interner.as_str(*s)).collect::<Vec<_>>().join("::")
            );
            let rel = syms.iter().any(|&sy| DeclName::ident(sy) == g.name);
            record("resolve_ns_path", ql, None, rel, res, used, &mut t);
        }
        for &n in &qns {
            view_tally();
            let r = ns_closure(ast, NsRef::Real(n), &cf);
            let used = view_tally();
            let res = r.map(|_| "ok");
            record("ns_closure", cx.nsref_s(NsRef::Real(n), &cf), None, false, res, used, &mut t);
        }
        query_us.push(q0.elapsed().as_secs_f64() * 1e6);
        setup_us.push(setup);
    }
    // Sanity candidates: pick up to `a.sanity` with a fixed seed.
    if a.sanity > 0 && !sanity_cands.is_empty() {
        let mut idx: Vec<usize> = (0..sanity_cands.len()).collect();
        for i in (1..idx.len()).rev() {
            let j = rng.below(i + 1);
            idx.swap(i, j);
        }
        for &k in &idx {
            if sanity.len() >= a.sanity {
                break;
            }
            let (mi, qi) = sanity_cands[k];
            let m = &moves[mi];
            let g = &gs[m.group];
            let q = &qs[qi];
            let Some(src) = spell_move(&cx, g, m, text) else { continue };
            let Some(qpath) = ns_components(&cx, q.ns) else { continue };
            let DeclNameView::Identifier(s) = ast.names.view(q.name) else { continue };
            sanity.push(SanityCase {
                src,
                qpath,
                qname: fe.interner.as_str(s).to_owned(),
                view: oks[k].clone().unwrap_or_default(),
                label: format!("{}::{} [{}] -> {}", cx.ns_path(g.ns), cx.name_s(g.name), g.kinds, cx.nsref_s(m.dest, &NsCounterfactual::NONE)),
            });
        }
    }
    let n = setup_us.len().max(1) as f64;
    let stat = |v: &[f64]| -> String {
        let mut s = v.to_vec();
        s.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let sum: f64 = s.iter().sum();
        let med = s.get(s.len() / 2).copied().unwrap_or(0.0);
        let max = s.last().copied().unwrap_or(0.0);
        format!("{{\"sum_us\":{sum:.1},\"mean_us\":{:.1},\"median_us\":{med:.1},\"max_us\":{max:.1}}}", sum / n)
    };
    let mut kinds_q: BTreeMap<String, u64> = BTreeMap::new();
    for q in &qs {
        bump(&mut kinds_q, format!("{:?}", q.kind));
    }
    let mut j = String::new();
    let _ = write!(
        j,
        "{{\"file\":{},\"parse_ok\":true,\"errors\":{errors},\"parse_ms\":{parse_ms:.1},\"prep_ms\":{prep_ms:.1},\"groups\":{},\"moves_total\":{total_moves},\"moves_run\":{},\"capped\":{capped},\"skipped_b_tu\":{skipped_b_tu},\"queries\":{},\"query_kinds\":{},\"paths\":{},\"closure_ns\":{},\"setup\":{},\"query\":{},",
        esc(&a.file.to_string_lossy()),
        gs.len(),
        moves.len(),
        qs.len(),
        json_map(&kinds_q),
        paths.len(),
        qns.len(),
        stat(&setup_us),
        stat(&query_us)
    );
    let _ = write!(
        j,
        "\"rule_dest\":{},\"by_rel\":{},\"rule_rel\":{},\"uniq\":{},\"outcome\":{},\"rule\":{},\"rule_all\":{},\"blame\":{},\"variant\":{},\"blame_where\":{},\"by_dest\":{},\"by_qkind\":{},\"by_mkind\":{},\"harness_err\":{},\"examples\":[{}]",
        json_map(&t.rule_dest),
        json_map(&t.by_rel),
        json_map(&t.rule_rel),
        json_map(&{
            let mut m = BTreeMap::new();
            for u in &t.uniq {
                let mut it = u.splitn(3, '|');
                let k = format!("{}|{}", it.next().unwrap_or(""), it.next().unwrap_or(""));
                bump(&mut m, k);
            }
            m
        }),
        json_map(&t.outcome),
        json_map(&t.rule),
        json_map(&t.rule_all),
        json_map(&t.blame),
        json_map(&t.variant),
        json_map(&t.blame_where),
        json_map(&t.by_dest),
        json_map(&t.by_qkind),
        json_map(&t.by_mkind),
        json_map(&harness_err),
        t.examples.join(",")
    );
    (j, sanity)
}

fn main() {
    let a = args();
    let text = std::fs::read_to_string(&a.file).expect("read main file");
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.decl_extents = true;
    opts.working_directory = Some(a.dir.clone());
    let t0 = Instant::now();
    let parse_done = std::sync::Mutex::new(0f64);
    let rep = run_front_end("kiln++", &a.cl, opts.clone(), |fe| {
        let parse_ms = t0.elapsed().as_secs_f64() * 1e3;
        *parse_done.lock().unwrap() = parse_ms;
        let errs = fe.diags.error_count();
        if errs > 0 {
            return (String::new(), Vec::new(), errs);
        }
        let (j, s) = run_unit(fe, &a, parse_ms, errs as u32, &text);
        // Sanity: re-parse each moved program and run the plain query.
        let mut sres: Vec<String> = Vec::new();
        for c in s {
            let mut ov = Overlay::new();
            let abs = if a.file.is_absolute() { a.file.clone() } else { a.dir.join(&a.file) };
            ov.replace(&abs, Arc::from(c.src.clone().into_bytes().into_boxed_slice())).expect("overlay");
            let mut o2 = opts.clone();
            o2.overlay = Some(Arc::new(ov));
            let qpath = c.qpath.clone();
            let qname = c.qname.clone();
            let r = run_front_end("kiln++", &a.cl, o2, move |fe2| {
                if fe2.diags.error_count() > 0 {
                    return Err("moved program rejected".to_string());
                }
                let cx2 = Cx { ast: fe2.ast, sm: fe2.sm, i: fe2.interner, main: fe2.main_file.unwrap() };
                let ast2 = fe2.ast;
                let mut cur = ast2.tu;
                for comp in &qpath {
                    let found = if comp.is_empty() {
                        ast2.members(cur).find(|&m| {
                            let d = ast2.decls.get(m);
                            d.kind() == DeclKind::Namespace && d.name().is_empty()
                        })
                    } else {
                        let nm = DeclName::ident(fe2.interner.intern(comp));
                        ast2.lookup_local(cur, nm).iter().find(|&d| ast2.decls.get(d).kind() == DeclKind::Namespace)
                    };
                    match found {
                        Some(f) => cur = ast2.first(f),
                        None => return Err(format!("namespace {comp} not found")),
                    }
                }
                let nm = DeclName::ident(fe2.interner.intern(&qname));
                let plain = lookup_in_namespace(ast2, NsRef::Real(cur), nm, &NsCounterfactual::NONE)
                    .map_err(|e| format!("{e:?}"))?;
                Ok(canon(&cx2, &plain, &HashMap::new()))
            });
            let verdict = match r {
                Ok(rep2) => match rep2.value {
                    Some(Ok(plain)) if plain == c.view => "match".to_string(),
                    Some(Ok(plain)) => format!("MISMATCH view={:?} moved={:?}", c.view, plain),
                    Some(Err(e)) => format!("skip: {e} (first error: {:?})", rep2.first_error.map(|f| f.message)),
                    None => "skip: no parse".into(),
                },
                Err(e) => format!("skip: {e}"),
            };
            sres.push(format!(
                "{{\"move\":{},\"query\":{},\"verdict\":{}}}",
                esc(&c.label),
                esc(&format!("{}::{}", c.qpath.join("::"), c.qname)),
                esc(&verdict)
            ));
        }
        (j, sres, 0)
    });
    let out = match rep {
        Ok(r) => match r.value {
            Some((j, s, 0)) if !j.is_empty() => format!("{j},\"sanity\":[{}]}}\n", s.join(",")),
            v => {
                let errs = v.map_or(r.errors as usize, |x| x.2 as usize);
                let fe = r.first_error.map(|f| {
                    format!("{}:{} {}", f.at.as_ref().map_or("?".into(), |p| p.file.clone()), f.at.as_ref().map_or(0, |p| p.line), f.message)
                });
                format!(
                    "{{\"file\":{},\"parse_ok\":false,\"errors\":{errs},\"parse_ms\":{:.1},\"first_error\":{}}}\n",
                    esc(&a.file.to_string_lossy()),
                    *parse_done.lock().unwrap(),
                    esc(&fe.unwrap_or_default())
                )
            }
        },
        Err(e) => format!(
            "{{\"file\":{},\"parse_ok\":false,\"errors\":-1,\"first_error\":{}}}\n",
            esc(&a.file.to_string_lossy()),
            esc(&format!("{e}"))
        ),
    };
    std::fs::write(&a.out, out).expect("write out");
}
