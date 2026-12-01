//! L1, the designator identity law (spec/ast.md §9.1 "Designators",
//! WP-3869), as a property test over generated subobject shapes.
//!
//! Each seed builds a class hierarchy from empty bases,
//! `[[no_unique_address]]` members, unions, a diamond with a virtual
//! base, arrays of arrays and bases followed by derived members, and a
//! global `g` of the top class. Pointer constants name every subobject
//! of `g` (`&x` and `&x + 1`, as `const void *` and, for `int` and
//! class objects, with their own type; a virtual base through each of
//! its paths), and the generator's model of [temp.type]/2 says which of
//! them are one value. Kiln must agree in both places L1 ties to it:
//! `__is_same(Tag<P>, Tag<Q>)` (one interned value) and the mangling of
//! `void mN(Tag<P>)`. With `clang++-19` the model is checked too: clang
//! must accept the same `static_assert`s and emit the same `mN` names.
//!
//! `KILN_L1_SEEDS=<n>` runs more seeds (default [`SEEDS`]).

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::process::{Command, Stdio};
use std::sync::Arc;

use kiln_abi::mangle;
use kiln_abi::{Arch, Target};
use kiln_ast::decl::DeclKind;
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

/// Seeds run by default.
const SEEDS: u64 = 24;

/// The most pointer constants one program names (pairs grow
/// quadratically); constants that share a value are always kept.
const MAX_CONSTS: usize = 72;

/// A deterministic xorshift64* generator.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
}

#[derive(Clone)]
enum Ty {
    Int,
    Arr(Box<Ty>, u32),
    Rec(usize),
}

struct Field {
    name: String,
    ty: Ty,
    nua: bool,
}

struct Rec {
    name: String,
    union: bool,
    bases: Vec<(usize, bool)>,
    fields: Vec<Field>,
    /// Has a virtual base somewhere (not trivially constructible: never
    /// a union member).
    virt: bool,
    /// Has an array subobject somewhere.
    arrays: bool,
}

/// One step of the model's designator.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum PStep {
    Base(usize),
    /// A virtual base of the complete object the path names before it.
    VBase(usize),
    Field(String),
    Index(u32, u32),
}

/// The model's identity of a pointer constant: its designator, past the
/// end, and its type (`void` or the object's).
type Key = (Vec<PStep>, bool, String);

struct Gen {
    rng: Rng,
    recs: Vec<Rec>,
    fields: usize,
}

impl Gen {
    fn field(&mut self, ty: Ty, nua: bool) -> Field {
        self.fields += 1;
        Field { name: format!("f{}", self.fields), ty, nua }
    }

    fn add(
        &mut self,
        p: &str,
        union: bool,
        bases: Vec<(usize, bool)>,
        fields: Vec<Field>,
    ) -> usize {
        let has = |t: &Ty, recs: &[Rec]| {
            let mut t = t;
            while let Ty::Arr(e, _) = t {
                t = e;
            }
            matches!(t, Ty::Rec(r) if recs[*r].virt)
        };
        let virt = bases.iter().any(|&(b, v)| v || self.recs[b].virt)
            || fields.iter().any(|f| has(&f.ty, &self.recs));
        let arrays = bases.iter().any(|&(b, _)| self.recs[b].arrays)
            || fields.iter().any(|f| self.has_array(&f.ty));
        let name = format!("{p}{}", self.recs.len());
        self.recs.push(Rec { name, union, bases, fields, virt, arrays });
        self.recs.len() - 1
    }

    fn has_array(&self, t: &Ty) -> bool {
        match t {
            Ty::Int => false,
            Ty::Arr(..) => true,
            Ty::Rec(r) => self.recs[*r].arrays,
        }
    }

    fn empty(&mut self) -> usize {
        self.add("E", false, Vec::new(), Vec::new())
    }

    /// `V { int; }`, `M : virtual V { int; }` twice, `D : M, M { int; }`.
    fn diamond(&mut self) -> usize {
        let f = self.field(Ty::Int, false);
        let vb = self.add("V", false, Vec::new(), vec![f]);
        let f = self.field(Ty::Int, false);
        let m1 = self.add("M", false, vec![(vb, true)], vec![f]);
        let f = self.field(Ty::Int, false);
        let m2 = self.add("M", false, vec![(vb, true)], vec![f]);
        let f = self.field(Ty::Int, false);
        self.add("D", false, vec![(m1, false), (m2, false)], vec![f])
    }

    fn int_array(&mut self) -> Ty {
        let n = 1 + self.rng.below(3) as u32;
        if self.rng.chance(40) {
            let m = 1 + self.rng.below(2) as u32;
            Ty::Arr(Box::new(Ty::Arr(Box::new(Ty::Int), m)), n)
        } else {
            Ty::Arr(Box::new(Ty::Int), n)
        }
    }

    fn member(&mut self, depth: u32, in_union: bool) -> Field {
        let pick = if depth == 0 { self.rng.below(4) } else { self.rng.below(7) };
        match pick {
            0 | 1 => self.field(Ty::Int, false),
            2 => {
                let t = self.int_array();
                self.field(t, false)
            }
            3 => {
                let e = self.empty();
                self.field(Ty::Rec(e), true)
            }
            _ => {
                let r = self.record(depth - 1, in_union);
                let t = if self.rng.chance(30) {
                    Ty::Arr(Box::new(Ty::Rec(r)), 1 + self.rng.below(2) as u32)
                } else {
                    Ty::Rec(r)
                };
                self.field(t, false)
            }
        }
    }

    fn structure(&mut self, depth: u32, in_union: bool) -> usize {
        let mut bases = Vec::new();
        if self.rng.chance(40) {
            bases.push((self.empty(), false));
        }
        if depth > 0 && self.rng.chance(45) {
            let b = if !in_union && self.rng.chance(35) {
                self.diamond()
            } else {
                self.structure(depth - 1, in_union)
            };
            bases.push((b, false));
        }
        if self.rng.chance(20) {
            bases.reverse();
        }
        let n = 1 + self.rng.below(3);
        let fields = (0..n).map(|_| self.member(depth, in_union)).collect();
        self.add("S", false, bases, fields)
    }

    fn record(&mut self, depth: u32, in_union: bool) -> usize {
        match self.rng.below(10) {
            0 if !in_union => self.diamond(),
            1 | 2 => {
                let n = 2 + self.rng.below(2);
                let mut fields = Vec::new();
                for _ in 0..n {
                    let f = match self.rng.below(3) {
                        0 | 1 => self.field(Ty::Int, false),
                        _ if depth > 0 => {
                            let r = self.structure(depth - 1, true);
                            self.field(Ty::Rec(r), false)
                        }
                        _ => self.field(Ty::Int, false),
                    };
                    // No arrays in unions: arithmetic in a union takes
                    // the extent of an array member holding the byte,
                    // whichever member the pointer designates
                    // (designator-union-sibling-array-arith.cpp, xfail).
                    let f = if self.has_array(&f.ty) { self.field(Ty::Int, false) } else { f };
                    fields.push(f);
                }
                self.add("U", true, Vec::new(), fields)
            }
            _ => self.structure(depth, in_union),
        }
    }

    fn source_of_records(&self, out: &mut String) {
        for r in &self.recs {
            let kw = if r.union { "union" } else { "struct" };
            let _ = write!(out, "{kw} {}", r.name);
            for (i, &(b, v)) in r.bases.iter().enumerate() {
                let sep = if i == 0 { " : " } else { ", " };
                let virt = if v { "virtual " } else { "" };
                let _ = write!(out, "{sep}{virt}{}", self.recs[b].name);
            }
            out.push_str(" {");
            for f in &r.fields {
                let nua = if f.nua { " [[no_unique_address]]" } else { "" };
                let (base, dims) = self.spell(&f.ty);
                let _ = write!(out, "{nua} {base} {}{dims};", f.name);
            }
            out.push_str(" };\n");
        }
    }

    /// A type's element spelling and its array bounds.
    fn spell(&self, ty: &Ty) -> (String, String) {
        match ty {
            Ty::Int => ("int".into(), String::new()),
            Ty::Rec(r) => (self.recs[*r].name.clone(), String::new()),
            Ty::Arr(elem, len) => {
                let (base, dims) = self.spell(elem);
                (base, format!("[{len}]{dims}"))
            }
        }
    }

    /// Every pointer constant naming subobject `expr` (path `path`; the
    /// complete object it is part of at `complete`) or one below it.
    fn visit(
        &self,
        expr: &str,
        ty: &Ty,
        path: &[PStep],
        complete: &[PStep],
        out: &mut Vec<(String, Key)>,
    ) {
        let canon = |past: bool| -> (Vec<PStep>, bool) {
            match path.last() {
                Some(&PStep::Index(i, len)) if past && i + 1 < len => {
                    let mut next = path.to_vec();
                    *next.last_mut().unwrap() = PStep::Index(i + 1, len);
                    (next, false)
                }
                _ => (path.to_vec(), past),
            }
        };
        let own = match ty {
            Ty::Int => Some("int".to_owned()),
            Ty::Rec(r) => Some(self.recs[*r].name.clone()),
            Ty::Arr(..) => None,
        };
        for past in [false, true] {
            let plus = if past { " + 1" } else { "" };
            let (steps, is_past) = canon(past);
            let cast = format!("static_cast<const void *>(&({expr}){plus})");
            out.push((cast, (steps.clone(), is_past, "void".into())));
            if let Some(own) = &own {
                out.push((format!("&({expr}){plus}"), (steps, is_past, own.clone())));
            }
        }
        match ty {
            Ty::Int => {}
            Ty::Arr(elem, len) => {
                for i in 0..*len {
                    let mut sub = path.to_vec();
                    sub.push(PStep::Index(i, *len));
                    self.visit(&format!("({expr})[{i}]"), elem, &sub, &sub, out);
                }
            }
            Ty::Rec(r) => {
                let rec = &self.recs[*r];
                for &(base, virt) in &rec.bases {
                    let mut sub = if virt { complete.to_vec() } else { path.to_vec() };
                    sub.push(if virt { PStep::VBase(base) } else { PStep::Base(base) });
                    let cast = format!("static_cast<{}&>({expr})", self.recs[base].name);
                    self.visit(&cast, &Ty::Rec(base), &sub, complete, out);
                }
                for f in &rec.fields {
                    let mut sub = path.to_vec();
                    sub.push(PStep::Field(f.name.clone()));
                    self.visit(&format!("({expr}).{}", f.name), &f.ty, &sub, &sub, out);
                }
            }
        }
    }
}

/// Program `seed`: its source and the number of pointer constants.
fn program(seed: u64) -> (String, Vec<Key>) {
    let mut g = Gen {
        rng: Rng(0x9E37_79B9_7F4A_7C15 ^ (seed.wrapping_mul(0xA24B_AED4_963E_E407) | 1)),
        recs: Vec::new(),
        fields: 0,
    };
    let root = g.structure(3, false);
    let mut consts = Vec::new();
    g.visit("g", &Ty::Rec(root), &[], &[], &mut consts);
    // Keep every constant that shares its value with another, then fill
    // up with the rest in a seeded order.
    let mut count: HashMap<&Key, usize> = HashMap::new();
    for (_, k) in &consts {
        *count.entry(k).or_default() += 1;
    }
    let (mut keep, mut rest): (Vec<_>, Vec<_>) =
        consts.iter().cloned().partition(|(_, k)| count[k] > 1);
    keep.truncate(MAX_CONSTS);
    while keep.len() < MAX_CONSTS && !rest.is_empty() {
        let i = g.rng.below(rest.len() as u64) as usize;
        keep.push(rest.swap_remove(i));
    }
    let mut src = String::from("template <auto P> struct Tag {};\n");
    g.source_of_records(&mut src);
    let _ = writeln!(src, "{} g;", g.recs[root].name);
    for (i, (e, _)) in keep.iter().enumerate() {
        let _ = writeln!(src, "using T{i} = Tag<{e}>;");
    }
    for i in 0..keep.len() {
        for j in i + 1..keep.len() {
            let not = if keep[i].1 == keep[j].1 { "" } else { "!" };
            let _ = writeln!(src, "static_assert({not}__is_same(T{i}, T{j}));");
        }
    }
    for i in 0..keep.len() {
        let _ = writeln!(src, "void m{i}(T{i}) {{}}");
    }
    (src, keep.into_iter().map(|(_, k)| k).collect())
}

/// `mN` and the rest of its mangled name after `_Z2mN`.
fn split_m(name: &str) -> Option<(usize, &str)> {
    let rest = name.strip_prefix("_Z")?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let len: usize = rest[..digits].parse().ok()?;
    let id = rest.get(digits..digits + len)?;
    let n = id.strip_prefix('m')?.parse().ok()?;
    Some((n, &rest[digits + len..]))
}

/// Kiln's errors, or its `mN` names by `N`.
fn kiln(src: &str) -> Result<HashMap<usize, String>, Vec<String>> {
    let sm = SourceManager::new();
    let file = sm.add_virtual("l1.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let tu = parse_tu(
        &sm,
        &interner,
        file,
        &engine,
        Target::for_arch(Arch::AArch64),
        &ParseOptions::default(),
        ConstexprLimits::default(),
    );
    let errors: Vec<String> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    if !errors.is_empty() {
        return Err(errors);
    }
    let ast = &tu.ast;
    let anon = &mut mangle::AnonIds::new().with_clang_compat(19);
    let mut names = HashMap::new();
    for d in ast.decls.ids() {
        if ast.decls.get(d).kind() == DeclKind::Function {
            let n = mangle::mangle_decl(ast, anon, d);
            if let Some((i, _)) = split_m(&n) {
                names.insert(i, n);
            }
        }
    }
    Ok(names)
}

/// clang's `mN` names, `None` without `clang++-19`.
fn clang(src: &str) -> Option<Result<HashMap<usize, String>, String>> {
    let mut child = Command::new("clang++-19")
        .args(["-x", "c++", "-std=c++26", "-S", "-emit-llvm", "-O0", "-fno-exceptions"])
        .args(["--target=aarch64-unknown-linux-gnu", "-o", "-", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    child.stdin.take().expect("stdin").write_all(src.as_bytes()).expect("write clang stdin");
    let out = child.wait_with_output().expect("clang++-19");
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Some(Err(err.lines().take(12).collect::<Vec<_>>().join("\n")));
    }
    let ir = String::from_utf8_lossy(&out.stdout);
    let mut names = HashMap::new();
    for (i, _) in ir.match_indices("define dso_local void @_Z") {
        let rest = &ir[i + "define dso_local void @".len()..];
        let end =
            rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len());
        if let Some((n, _)) = split_m(&rest[..end]) {
            names.insert(n, rest[..end].to_owned());
        }
    }
    Some(Ok(names))
}

#[test]
fn designator_identity_law() {
    let seeds = std::env::var("KILN_L1_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(SEEDS);
    let mut failures = Vec::new();
    let (mut consts, mut pairs, mut equal, mut with_clang) = (0usize, 0usize, 0usize, 0usize);
    let dump = |seed: u64, src: &str| {
        let p = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("designator-l1-{seed}.cpp"));
        let _ = std::fs::write(&p, src);
        p.display().to_string()
    };
    for seed in 0..seeds {
        let (src, keys) = program(seed);
        consts += keys.len();
        let ours = match kiln(&src) {
            Ok(n) => n,
            Err(e) => {
                let p = dump(seed, &src);
                failures.push(format!("seed {seed} ({p}): kiln: {}", e.join("; ")));
                continue;
            }
        };
        // L1 in the mangling: equal names exactly for equal values.
        let tail = |i: usize| ours.get(&i).and_then(|n| split_m(n)).map(|(_, t)| t);
        for i in 0..keys.len() {
            for j in i + 1..keys.len() {
                pairs += 1;
                let same = keys[i] == keys[j];
                equal += usize::from(same);
                if (tail(i) == tail(j)) != same || tail(i).is_none() {
                    let p = dump(seed, &src);
                    failures.push(format!(
                        "seed {seed} ({p}): T{i} {:?} / T{j} {:?}: model says {}, kiln mangles {:?} and {:?}",
                        keys[i], keys[j], if same { "equal" } else { "distinct" }, ours.get(&i), ours.get(&j)
                    ));
                }
            }
        }
        match clang(&src) {
            None => {}
            Some(Err(e)) => {
                let p = dump(seed, &src);
                failures.push(format!("seed {seed} ({p}): clang++-19 rejects the model: {e}"));
            }
            Some(Ok(theirs)) => {
                with_clang += 1;
                for i in 0..keys.len() {
                    if theirs.get(&i) != ours.get(&i) {
                        let p = dump(seed, &src);
                        failures.push(format!(
                            "seed {seed} ({p}): m{i}: clang {:?}, kiln {:?}",
                            theirs.get(&i),
                            ours.get(&i)
                        ));
                    }
                }
            }
        }
    }
    eprintln!(
        "designator L1: {seeds} programs, {consts} constants, {pairs} pairs ({equal} equal), {with_clang} checked against clang++-19"
    );
    if with_clang == 0 {
        assert!(
            std::env::var("KILN_REQUIRE_LLVM").as_deref() != Ok("1"),
            "clang++-19 not found and KILN_REQUIRE_LLVM=1"
        );
    }
    failures.truncate(40);
    assert!(failures.is_empty(), "L1 failures:\n{}", failures.join("\n"));
}
