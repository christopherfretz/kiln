//! The operand-role table (`kiln_ast::roles`, spec/ast.md §20) against
//! real ASTs: every word of every expression, statement, attribute and
//! type node a translation unit builds holds what its kind's row says
//! (an id in range, 0 where the role is zero, an enum value at most its
//! maximum, bits only in the row's fields). A tooling client reads the
//! raw words through this table, so a builder that writes a word the
//! table does not describe fails here.
//!
//! `KILN_ROLES_DIR=<dir> cargo test -p kiln_parse --test operand_roles
//! -- --ignored` runs the same check over every `.cpp` file of a
//! directory tree.

use std::sync::Arc;

use kiln_ast::attr::{AttrKind, AttrNode};
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::RawId;
use kiln_ast::roles::{
    ATTR_FLAGS, Field, Role, Words, attr_roles, expr_roles, stmt_roles, type_roles,
};
use kiln_ast::{Ast, AttrId, ExprId, ListId, QualType, StmtId, TypeId};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

/// Reduced from real code: templates and their instantiations, lambdas,
/// casts, new/delete, initialization forms, structured bindings, the
/// statement kinds, attributes on declarations and statements.
const SRC: &str = r#"
extern "C" int printf(const char *, ...);
extern "C" void *malloc(decltype(sizeof 0));
namespace std { using size_t = decltype(sizeof 0);
  template <class E> struct initializer_list { const E *b; size_t n;
    constexpr initializer_list() : b(nullptr), n(0) {}
    constexpr const E *begin() const { return b; } constexpr const E *end() const { return b + n; } }; }
void done(int *);
struct B { virtual ~B() {} int bx = 1; };
struct D : B { int dx; D(int x) : dx(x) {} D() : D(0) {} int get() const { return dx; } };
struct Agg { int a; double b[2]; };
union U { int i; float f; };
enum class Col : unsigned char { red, green = 4 };
template <class T, int N = 3> struct Arr {
  T v[N];
  constexpr T at(int i) const { return v[i]; }
  template <class U> static constexpr bool same = __is_same(T, U);
};
template <class... Ts> constexpr auto sum(Ts... ts) { return (ts + ... + 0); }
template <class T> concept Small = sizeof(T) <= 8 && requires(T t) { t + t; { t } -> Small; };
template <Small T> constexpr T twice(T t) noexcept(noexcept(t + t)) { return t + t; }
template <class T> typename T::type dep_fn(T t, decltype(t.x) *p = nullptr);
template <class T> using DepUnqual = __typeof_unqual__(T);
template <int N> using DepBit = _BitInt(N + 1);
template <class T> struct Holder { T t; auto get() -> decltype(t.get()) { return t.get(); } };
__attribute__((visibility("hidden"))) int hidden_var;
__thread int tls_var __attribute__((tls_model("initial-exec")));
__attribute__((constructor(200))) void ctor_fn();
void nn(int *, int *) __attribute__((nonnull(2)));
[[nodiscard("why")]] int must();
[[deprecated("old")]] int old_var;
typedef int V4 __attribute__((vector_size(16)));
int run(int k, ...) {
  int v __attribute__((cleanup(done))) = 1;
  D d(k);
  B *bp = &d;
  D *dp = dynamic_cast<D *>(bp);
  const D &cr = static_cast<const D &>(*dp);
  long l = (long)k + reinterpret_cast<long>(nullptr) * 0;
  int *np = new int[3]{1, 2, 3};
  delete[] np;
  D *one = new D(2);
  delete one;
  Agg ag{1, {2.0, 3.0}};
  Agg ag2 = {.a = 4};
  U u{.f = 1.0f};
  auto [x1, x2] = ag;
  int arr[] = {1, 2, 3};
  for (int e : arr) k += e;
  for (int i = 0; i < 3; ++i) { if (i == 1) continue; k ^= i; }
  while (k > 100) k /= 2;
  do { --k; } while (k > 50);
  switch (k) { case 0: k = 1; [[fallthrough]]; case 1 ... 3: break; default: ; }
  if constexpr (sizeof(int) == 4) k += 1; else k -= 1;
  auto lam = [=, &v](int z) mutable { return z + k + v; };
  auto glam = []<class T>(T t) { return t; };
  k += lam(1) + glam(2) + sum(1, 2, 3) + twice(4) + Arr<int>{{1, 2, 3}}.at(1);
  k += Arr<int>::same<int> + sizeof(Agg) + alignof(D) + __builtin_offsetof(Agg, b[1]);
  k += noexcept(run(0)) + (k ? 1 : 2) + (k ?: 3) + "str"[0] + L'c' + u8'x';
  k += 0x1fULL + 1.5 + (int)Col::green + typeid(D).name()[0] + cr.get() + (int)l;
  V4 vec = {1, 2, 3, 4};
  k += vec[2] + __builtin_choose_expr(1, 2, 3) + ({ int s = 4; s; });
  __builtin_va_list ap;
  __builtin_va_start(ap, k);
  k += __builtin_va_arg(ap, int);
  __builtin_va_end(ap);
  int at = 0;
  __atomic_fetch_add(&at, 1, __ATOMIC_SEQ_CST);
  try { throw D(1); } catch (const D &e) { k += e.get(); } catch (...) { throw; }
  static_assert(__is_trivially_copyable(Agg));
  goto out;
out:
  [[assume(k > 0)]];
  asm volatile("" ::: "memory");
  return printf("%d %p", k, malloc(4)) + x1 + (int)x2 + ag2.a + u.i + (dp != nullptr);
}
"#;

fn parse(src: &str) -> Ast {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let target = Target::for_arch(Arch::X86_64);
    let opts = ParseOptions::default();
    parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default()).ast
}

/// Checks words against roles, collecting what does not fit.
struct Check<'a> {
    ast: &'a Ast,
    bad: Vec<String>,
    /// The words checked, per role kind (the test asserts coverage).
    seen: usize,
}

impl Check<'_> {
    fn in_range(w: u32, len: usize) -> bool {
        w != 0 && (w as usize) <= len
    }

    fn list(&self, w: u32) -> Option<&[u32]> {
        let id = ListId::from_raw(w)?;
        let ast = self.ast;
        ((w as usize) < ast.lists.count() + 2).then(|| ast.lists.get(id))
    }

    /// Whether `w` fits `r` (after resolving its conditions on the node's
    /// `flags` and `aux`).
    fn fits(&self, r: &Role, w: u32, cx: Words) -> bool {
        let ast = self.ast;
        match *r.resolve(cx) {
            Role::Zero => w == 0,
            Role::Expr => Self::in_range(w, ast.exprs.len()),
            Role::Stmt => Self::in_range(w, ast.stmts.len()),
            Role::Decl => Self::in_range(w, ast.decls.len()),
            Role::Attr => Self::in_range(w, ast.attrs.len()),
            Role::TypeId => Self::in_range(w, ast.types.len()),
            Role::Type => {
                QualType::from_raw(w).is_some_and(|q| q.ty().index() as usize <= ast.types.len())
            }
            Role::SymbolPlusOne => Self::in_range(w, ast.symbols().len()),
            Role::Opt(inner) => w == 0 || self.fits(inner, w, cx),
            Role::List(inner) => {
                self.list(w).is_some_and(|list| list.iter().all(|&e| self.fits(inner, e, cx)))
            }
            Role::HeadedList { head, tail } => {
                self.list(w).and_then(<[u32]>::split_first).is_some_and(|(&first, rest)| {
                    self.fits(head, first, cx) && rest.iter().all(|&e| self.fits(tail, e, cx))
                })
            }
            Role::Enum { max, .. } => w <= max,
            Role::Bool => w <= 1,
            Role::Bits(fs) => {
                let all = fs.iter().fold(0, |m, f| m | f.mask());
                w & !all == 0 && fs.iter().all(|f| self.fits(f.role, (w & f.mask()) >> f.lo, cx))
            }
            _ => true,
        }
    }

    fn word(&mut self, what: &dyn Fn() -> String, r: &Role, w: u32, cx: Words) {
        self.seen += 1;
        if !self.fits(r, w, cx) {
            self.bad.push(format!("{}: {w:#x} is not {:?}", what(), r.resolve(cx)));
        }
    }

    /// The flag bits outside `fields` (within `mask`) are clear.
    fn flags(&mut self, what: &dyn Fn() -> String, fields: &[&[Field]], mask: u8, flags: u8) {
        let known = fields.iter().flat_map(|f| f.iter()).fold(0u8, |m, f| m | f.mask() as u8);
        if flags & mask & !known != 0 {
            self.bad.push(format!("{}: flags {flags:#x} outside the row's", what()));
        }
    }

    fn all(&mut self) {
        let ast = self.ast;
        for i in 1..=ast.exprs.len() {
            let n = *ast.exprs.get(ExprId::new(i as u32));
            let r = expr_roles(n.kind());
            let (f, aux) = (n.raw_bits(), u16::from(n.aux()));
            let cx = Words { flags: f, aux, a: n.a(), b: n.b() };
            let what = || format!("expr {i} {:?}", n.kind());
            self.word(&|| format!("{} a", what()), &r.a, n.a(), cx);
            self.word(&|| format!("{} b", what()), &r.b, n.b(), cx);
            self.word(&|| format!("{} aux", what()), &r.aux, u32::from(aux), cx);
            self.flags(&what, &[r.flags], 0xf0, f);
        }
        for i in 1..=ast.stmts.len() {
            let n = *ast.stmts.get(StmtId::new(i as u32));
            let r = stmt_roles(n.kind());
            // A statement has no flags byte (WP-2026): per-kind bits live in `aux`.
            let cx = Words { flags: 0, aux: n.aux(), a: n.a(), b: n.b() };
            let what = || format!("stmt {i} {:?}", n.kind());
            self.word(&|| format!("{} a", what()), &r.a, n.a(), cx);
            self.word(&|| format!("{} b", what()), &r.b, n.b(), cx);
            self.word(&|| format!("{} aux", what()), &r.aux, u32::from(n.aux()), cx);
        }
        for i in 1..=ast.attrs.len() {
            let n = *ast.attrs.get(AttrId::new(i as u32));
            let Some(r) = attr_roles(n.kind) else {
                self.bad.push(format!("attr {i}: kind {} has no row", n.kind.0));
                continue;
            };
            let cx = Words { flags: n.flags, aux: 0, a: n.a, b: n.b };
            let what = || format!("attr {i} kind {}", n.kind.0);
            self.word(&|| format!("{} a", what()), &r.a, n.a, cx);
            self.word(&|| format!("{} b", what()), &r.b, n.b, cx);
            self.flags(&what, &[ATTR_FLAGS, r.flags], 0xff, n.flags);
        }
        for i in 1..=ast.types.len() {
            let t = TypeId::new(i as u32);
            let n = ast.types.node(t);
            let r = type_roles(n.kind());
            let cx = Words { flags: n.flags().bits(), aux: n.aux(), a: 0, b: 0 };
            let what = || format!("type {i} {:?}", n.kind());
            self.word(&|| format!("{} aux", what()), &r.aux, u32::from(n.aux()), cx);
            if r.words.is_empty() {
                self.word(&|| format!("{} data", what()), &r.data, n.data(), cx);
            }
            for (j, (role, w)) in r.words.iter().zip(ast.types.payload_words(t)).enumerate() {
                self.word(&|| format!("{} word {j}", what()), role, w, cx);
            }
        }
    }
}

fn check(ast: &Ast) -> Check<'_> {
    let mut c = Check { ast, bad: Vec::new(), seen: 0 };
    c.all();
    c
}

/// Every word of the source's AST fits its kind's row.
#[test]
fn every_word_fits_its_role() {
    let ast = parse(SRC);
    let c = check(&ast);
    assert!(c.seen > 2000, "the source builds many nodes ({} words)", c.seen);
    assert!(c.bad.is_empty(), "{} words outside their roles:\n{}", c.bad.len(), c.bad.join("\n"));
}

/// WP-4558: semantic rejection leaves the written operands in the arena.
#[test]
fn rejected_parameter_index_operands_fit_their_roles() {
    let sm = SourceManager::new();
    let file = sm
        .add_virtual(
            "rejected.cpp",
            "void release(int);\n\
             void* c1() __attribute__((malloc(release)));\n\
             void* c2() __attribute__((malloc(release, 1)));\n\
             int print(int, ...) __attribute__((format(printf, 1, 2)));\n"
                .to_owned(),
        )
        .unwrap();
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions { clang_compat: 22, ..ParseOptions::default() };
    let ast = parse_tu(
        &sm,
        &interner,
        file,
        &engine,
        Target::for_arch(Arch::X86_64),
        &opts,
        ConstexprLimits::default(),
    )
    .ast;
    assert_eq!(engine.error_count(), 3);

    let written: Vec<_> = (1..=ast.attrs.len())
        .map(|i| ast.attrs.get(AttrId::new(u32::try_from(i).unwrap())))
        .filter(|node| node.flags == AttrNode::WRITTEN_PARAMETER_INDICES)
        .collect();
    let [one, two, format] = written.as_slice() else {
        panic!("expected three rejected written attributes, found {}", written.len());
    };
    assert_eq!(
        (one.kind, two.kind, format.kind),
        (AttrKind::MALLOC, AttrKind::MALLOC, AttrKind::FORMAT)
    );
    assert_ne!(one.a, 0);
    assert_eq!(one.b, 0);
    assert_ne!(two.a, 0);
    let index = |raw| ast.exprs.int_value(ExprId::from_raw(raw).unwrap());
    assert_eq!(index(two.b), Some(1));
    let args = ast.lists.get(ListId::from_raw(format.b).unwrap());
    assert_eq!(args.len(), 2);
    assert_eq!((index(args[0]), index(args[1])), (Some(1), Some(2)));

    let c = check(&ast);
    assert!(c.bad.is_empty(), "{}", c.bad.join("\n"));
}

/// WP-4565: the original Clang 22 fixture leaves six retained operand
/// lists in the arena, including missing identifiers and a string argument.
#[test]
fn triaged_parameter_index_operands_fit_their_roles() {
    let ast =
        parse(include_str!("../../../tests/conformance/dcl.attr/parameter-indices-clang22.cpp"));
    let written: Vec<_> = (1..=ast.attrs.len())
        .map(|i| ast.attrs.get(AttrId::new(u32::try_from(i).unwrap())))
        .filter(|node| node.kind == AttrKind::TRIAGED)
        .map(|node| ast.lists.get(ListId::from_raw(node.b).expect("retained operands")))
        .collect();
    let [tag, pointer_tag, implicit_tag, format_matches, format_arg, ownership] =
        written.as_slice()
    else {
        panic!("expected six triaged attributes, found {}", written.len());
    };
    let ident = |name| ast.symbols().get(name).unwrap().index() + 1;
    let expr = |raw| ExprId::from_raw(raw).expect("expression operand");
    let index = |raw| ast.exprs.int_value(expr(raw));
    for tag in [tag, pointer_tag, implicit_tag] {
        let &[head, 0, a, b] = *tag else { panic!("expected a tag and two indices: {tag:?}") };
        assert_eq!(head, ident("mpi"));
        assert_eq!((index(a), index(b)), (Some(1), Some(2)));
    }
    let &[head, 0, at, format] = *format_matches else {
        panic!("expected an archetype, index and format string: {format_matches:?}");
    };
    assert_eq!(head, ident("printf"));
    assert_eq!(index(at), Some(2));
    assert_eq!(ast.exprs.get(expr(format)).kind(), ExprKind::StringLiteral);
    let &[0, at] = *format_arg else { panic!("expected just an index: {format_arg:?}") };
    assert_eq!(index(at), Some(2));
    let &[head, 0, at] = *ownership else {
        panic!("expected an ownership module and index: {ownership:?}");
    };
    assert_eq!(head, ident("malloc"));
    assert_eq!(index(at), Some(2));

    let c = check(&ast);
    assert!(c.bad.is_empty(), "{}", c.bad.join("\n"));
}

/// WP-4565: check the symbol head and each expression word in `TRIAGED.b`.
#[test]
fn rejects_malformed_triaged_operands() {
    let mut ast = parse("const char* select(int, const char*) __attribute__((format_arg(2)));");
    let seed = (1..=ast.attrs.len())
        .map(|i| *ast.attrs.get(AttrId::new(u32::try_from(i).unwrap())))
        .find(|node| node.kind == AttrKind::TRIAGED)
        .expect("format_arg retains a triaged node");
    let good = ast.lists.get(ListId::from_raw(seed.b).expect("retained operands"));
    let &[0, expr] = good else { panic!("expected one index: {good:?}") };
    assert_eq!(ast.exprs.int_value(ExprId::from_raw(expr).unwrap()), Some(2));

    let malformed: &[(&str, &[u32])] = &[
        ("out-of-range head symbol", &[0xdead_beef, expr]),
        ("out-of-range index expression", &[0, 0x7fff_ffff]),
        ("out-of-range trailing expression", &[0, expr, 0x1234_5678]),
        ("out-of-range head and expressions", &[0xffff_ffff, 0xffff_fffe, 0xffff_fffd]),
        ("missing head word", &[]),
    ];
    let expected: Vec<_> = malformed
        .iter()
        .map(|(label, words)| {
            let b = ast.lists.push_raw(words).raw();
            let id = ast.attrs.push(AttrNode { b, ..seed });
            (label, format!("attr {} kind {} b:", id.raw(), seed.kind.0))
        })
        .collect();
    let c = check(&ast);
    assert_eq!(c.bad.len(), malformed.len(), "{:?}", c.bad);
    for (label, prefix) in expected {
        assert!(c.bad.iter().any(|error| error.starts_with(&prefix)), "{label}: {:?}", c.bad);
    }

    let limit = u32::try_from(ast.symbols().len()).unwrap();
    assert!(limit > 0);
    assert!(c.fits(&Role::SymbolPlusOne, limit, Words::default()));
    assert!(!c.fits(&Role::SymbolPlusOne, limit + 1, Words::default()));
}

/// WP-4550: checked declaration attributes hold the consumed form, including
/// on redeclarations, an instantiated declaration, and a system header.
#[test]
fn attached_parameter_index_flags_are_consumed() {
    for clang_compat in [19, 22] {
        let mut source = String::from(
            r#"
            #include "indices.h"
            [[gnu::nonnull(2)]] void pointer(int*, int*);
            void* size(unsigned, unsigned) __attribute__((alloc_size(1, 2)));
            void* size(unsigned a, unsigned b) __attribute__((alloc_size(1, 2)));
            template<class T> __attribute__((alloc_align(2))) void* alignment(T, T);
            void* instantiate = alignment(1u, 8u);
            [[clang::acquire_capability]]
            int print(int, const char*, ...) __attribute__((format(printf, 2, 3)));
            [[gnu::format_arg(2), gnu::nonnull(2)]] const char* passthrough(int, const char*);
            "#,
        );
        let mut expected = vec![
            ("system_pointer", AttrKind::NONNULL, AttrNode::CHECKED, 1),
            ("system_size", AttrKind::ALLOC_SIZE, AttrNode::CHECKED, 1),
            ("system_alignment", AttrKind::ALLOC_ALIGN, AttrNode::CHECKED, 1),
            ("system_print", AttrKind::FORMAT, AttrNode::CHECKED, 1),
            ("system_allocate", AttrKind::MALLOC, AttrNode::CHECKED, 1),
            ("pointer", AttrKind::NONNULL, AttrNode::CHECKED | AttrNode::GNU_SCOPED, 1),
            ("size", AttrKind::ALLOC_SIZE, AttrNode::CHECKED, 2),
            ("alignment", AttrKind::ALLOC_ALIGN, AttrNode::CHECKED, 2),
            ("print", AttrKind::FORMAT, AttrNode::CHECKED, 1),
            ("passthrough", AttrKind::NONNULL, AttrNode::CHECKED | AttrNode::GNU_SCOPED, 1),
        ];
        let mut header = String::from(
            "#pragma GCC system_header\n\
             void system_pointer(int*, int*) __attribute__((nonnull(2)));\n\
             void* system_size(unsigned, unsigned) __attribute__((alloc_size(1, 2)));\n\
             void* system_alignment(unsigned, unsigned) __attribute__((alloc_align(2)));\n\
             int system_print(int, const char*, ...) __attribute__((format(printf, 2, 3)));\n\
             void* system_allocate() __attribute__((malloc));\n",
        );
        if clang_compat == 22 {
            source.push_str(
                "void release(void*); void* create() __attribute__((malloc(release, 1)));",
            );
            expected.push(("create", AttrKind::MALLOC, AttrNode::CHECKED, 1));
            header.push_str(
                "void system_release(void*);\n\
                 void* system_create() __attribute__((malloc(system_release, 1)));\n",
            );
            expected.push(("system_create", AttrKind::MALLOC, AttrNode::CHECKED, 1));
        }
        let sm = SourceManager::new();
        let file = sm.add_virtual("indices.cpp", source).unwrap();
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let opts = ParseOptions { clang_compat, ..ParseOptions::default() };
        let mut pp =
            kiln_pp::Preprocessor::new(&sm, &engine, &interner, kiln_pp::PpOptions::new(opts.std));
        pp.set_include_resolver(Box::new(
            kiln_pp::MemoryResolver::new().with_header("indices.h", &header),
        ));
        pp.enter_main_file(file);
        let (tu, _) = kiln_parse::parse_preprocessed(
            pp,
            Arc::clone(&interner),
            &engine,
            Target::for_arch(Arch::X86_64),
            &opts,
            ConstexprLimits::default(),
        );
        assert_eq!(engine.error_count(), 0, "clang {clang_compat}: {:?}", sink.diagnostics());
        let ast = &tu.ast;
        for (name, kind, flags, count) in expected {
            let nodes: Vec<_> = ast
                .decls
                .ids()
                .filter(|&d| {
                    let decl = ast.decls.get(d);
                    decl.kind().is_function()
                        && decl.name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
                })
                .flat_map(|d| ast.lists.iter::<AttrId>(ast.attrs.of_decl(d)))
                .map(|a| ast.attrs.get(a))
                .filter(|a| a.kind == kind)
                .collect();
            assert_eq!(nodes.len(), count, "clang {clang_compat}: {name}");
            for node in nodes {
                assert_eq!(node.flags, flags, "clang {clang_compat}: {name}");
                assert_eq!(sm.is_in_system_header(node.loc), name.starts_with("system_"));
                assert_checked_index_operands(ast, node, name);
            }
        }
        assert_triaged_nodes_are_unattached(ast, clang_compat);
    }
}

fn assert_triaged_nodes_are_unattached(ast: &Ast, clang_compat: u32) {
    // Successful subject checks leave both forms in the arena while the
    // implemented format and nonnull attributes attach.
    let triaged: Vec<_> = (1..=ast.attrs.len())
        .map(|i| ast.attrs.get(AttrId::new(u32::try_from(i).unwrap())))
        .filter(|node| node.kind == AttrKind::TRIAGED)
        .collect();
    let [empty, retained] = triaged.as_slice() else {
        panic!("clang {clang_compat}: expected two triaged nodes, found {}", triaged.len());
    };
    assert_eq!(empty.b, 0);
    let args = ast.lists.get(ListId::from_raw(retained.b).unwrap());
    let &[0, arg] = args else { panic!("clang {clang_compat}: expected an index: {args:?}") };
    assert_eq!(ast.exprs.int_value(ExprId::from_raw(arg).unwrap()), Some(2));
    for decl in ast.decls.ids() {
        for attr in ast.lists.iter::<AttrId>(ast.attrs.of_decl(decl)) {
            assert_ne!(ast.attrs.get(attr).kind, AttrKind::TRIAGED);
        }
    }
    let c = check(ast);
    assert!(c.bad.is_empty(), "clang {clang_compat}: {}", c.bad.join("\n"));
}

fn assert_checked_index_operands(ast: &Ast, node: &AttrNode, name: &str) {
    let index = |raw| ast.exprs.int_value(ExprId::from_raw(raw).expect("index expression"));
    match node.kind {
        AttrKind::NONNULL => {
            let args = ast.lists.get(ListId::from_raw(node.a).unwrap());
            assert_eq!(args.len(), 1, "{name}");
            assert_eq!(index(args[0]), Some(2), "{name}");
        }
        AttrKind::ALLOC_SIZE => {
            assert_eq!((index(node.a), index(node.b)), (Some(1), Some(2)), "{name}");
        }
        AttrKind::ALLOC_ALIGN => {
            assert_eq!((index(node.a), node.b), (Some(2), 0), "{name}");
            let operand = ast.exprs.get(ExprId::from_raw(node.a).unwrap());
            assert_ne!(operand.loc(), node.loc, "{name}: recheck preserves the operand location");
        }
        AttrKind::FORMAT => assert_eq!(node.b, 2 | 3 << 16, "{name}"),
        AttrKind::MALLOC => assert_eq!((node.a, node.b), (0, 0), "{name}"),
        _ => unreachable!(),
    }
}

/// The same check over the `.cpp` files of `KILN_ROLES_DIR`.
#[test]
#[ignore = "set KILN_ROLES_DIR to a directory of sources"]
fn every_word_fits_its_role_in_a_directory() {
    let Ok(dir) = std::env::var("KILN_ROLES_DIR") else { return };
    let mut files = Vec::new();
    let mut todo = vec![std::path::PathBuf::from(dir)];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).expect("a directory").flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else if p.extension().is_some_and(|x| x == "cpp") {
                files.push(p);
            }
        }
    }
    files.sort();
    // The driver's compile thread has a large stack; a deep test needs one
    // here too (a debug build's frames are larger).
    let n = files.len();
    let worker = std::thread::Builder::new().stack_size(1 << 30).spawn(move || {
        let mut bad = Vec::new();
        for f in &files {
            let Ok(src) = std::fs::read_to_string(f) else { continue };
            // A file's own `//@ args:` are not applied, so a front-end
            // panic on one is reported, not fatal to the run.
            let Ok(ast) = std::panic::catch_unwind(|| parse(&src)) else {
                bad.push(format!("{}: the front end panicked", f.display()));
                continue;
            };
            let c = check(&ast);
            bad.extend(c.bad.into_iter().take(5).map(|b| format!("{}: {b}", f.display())));
        }
        bad
    });
    let bad = worker.expect("a thread").join().expect("no panic");
    eprintln!("{n} files");
    assert!(bad.is_empty(), "{} words outside their roles:\n{}", bad.len(), bad.join("\n"));
}
