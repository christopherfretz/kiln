//! WP-5388: Undefined local-class member functions ([class.local]/2) and
//! move-stable per-member identity (`LinkageSymbol::member_key`).

use super::{
    BTreeMap, BTreeSet, Command, DeclIdentityMove, DeclName, Elsewhere, Emission, LinkageEntity,
    OnUse, Overlay, RENAME, TuLinkage, V, linkage_names, linkage_names_after_move, nm, parse, row,
    run, scratch,
};
use kiln_driver::linkage_names::{LinkageUnknown, Unknown};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

fn parse_cpp17<R: Send>(
    path: &Path,
    compat: u32,
    overlay: Option<Overlay>,
    check: impl FnOnce(&kiln_driver::front_end::FrontEnd<'_, '_>) -> R + Send,
) -> R {
    let args = [
        "-std=c++17".to_owned(),
        "-fsyntax-only".into(),
        format!("-fclang-compat={compat}"),
        path.to_str().unwrap().to_owned(),
    ];
    let mut opts = kiln_driver::front_end::FrontEndOptions::default();
    opts.static_init_facts = true;
    opts.overlay = overlay.map(Arc::new);
    let report = kiln_driver::front_end::run_front_end("kiln++", &args, opts, check).unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    report.value.unwrap()
}

fn clang_nm_cpp17(path: &Path, obj: &Path, compat: u32) -> BTreeMap<String, char> {
    let clang = format!("clang++-{compat}");
    run(Command::new(&clang).args(["-std=c++17", "-O0", "-c"]).arg(path).arg("-o").arg(obj));
    nm(obj)
}

type MemberKey = (Option<Box<[u8]>>, V);
type LedgerMap<'a> = HashMap<MemberKey, (&'a str, Emission)>;

fn ledger_map(e: &LinkageEntity) -> LedgerMap<'_> {
    let syms = e.symbols.as_deref().unwrap_or_else(|err| {
        panic!("expected Ok symbols on {}, got Err({err:?})", e.qualified_name)
    });
    let mut map = HashMap::new();
    for s in syms {
        let key = (s.member_key.clone(), s.variant);
        assert!(
            map.insert(key, (s.name.as_ref(), s.emission)).is_none(),
            "duplicate (member_key, variant) in {}: {s:?}",
            e.qualified_name
        );
    }
    map
}

fn assert_pre_post_match(pre: &LinkageEntity, post: &LinkageEntity, label: &str) {
    assert!(pre.key.is_some(), "{label}: pre key missing");
    assert_eq!(pre.key, post.key, "{label}: entity keys must match across move");
    let pre_map = ledger_map(pre);
    let post_map = ledger_map(post);
    assert_eq!(
        pre_map.len(),
        post_map.len(),
        "{label}: symbol count mismatch between pre ({}) and post ({})",
        pre_map.len(),
        post_map.len()
    );
    for (k, (_, pre_em)) in &pre_map {
        let Some((_, post_em)) = post_map.get(k) else {
            panic!("{label}: pre key {k:?} missing in post");
        };
        assert_eq!(pre_em, post_em, "{label}: emission mismatch for {k:?}");
    }
}

/// Minimal `_Guard` repro: unused bodiless private copy constructor of a local
/// class is omitted (matching `clang++-19`/`22` `nm`), while `_Guard(T*)` and
/// `~_Guard()` carry distinct, move-stable `member_key`s across `legacy -> acme`.
#[test]
fn wp5388_minimal_guard_repro_nm_parity_and_move_stability() {
    const PRE: &str = "namespace std_like {
  template <typename T> void push(T) {
    struct _Guard {
      _Guard(T*) {}
      ~_Guard() {}
    private:
      _Guard(const _Guard&);
    };
    T x{};
    _Guard g(&x);
  }
}
namespace legacy { struct S { int x; }; }
void use() { std_like::push(legacy::S{1}); }
";
    let post_src = PRE.replace("legacy", "acme");
    let dir = scratch::scratch("wp5388-min-guard");
    let path = dir.join("unit.cpp");
    std::fs::write(&path, PRE).unwrap();

    for compat in [19, 22] {
        let (pre_rename, pre_move) = parse_cpp17(&path, compat, None, |fe| {
            let ast = fe.ast;
            let legacy_ns = ast
                .lookup_local(ast.tu, DeclName::ident(ast.symbols().get("legacy").unwrap()))
                .single()
                .unwrap();
            let s_decl = ast
                .lookup_local(legacy_ns, DeclName::ident(ast.symbols().get("S").unwrap()))
                .single()
                .unwrap();
            let mv = DeclIdentityMove::new(ast, fe.sm, RENAME, &[s_decl], &[]).unwrap();
            (linkage_names(fe, Some(RENAME)), linkage_names_after_move(fe, &mv))
        });

        let mut overlay = Overlay::new();
        overlay.replace(&path, Arc::from(post_src.as_bytes())).unwrap();
        let post = parse_cpp17(&path, compat, Some(overlay), |fe| linkage_names(fe, None));

        let pre_push = row(&pre_rename, "std_like::push");
        let pre_move_push = row(&pre_move, "std_like::push");
        let post_push = row(&post, "std_like::push");

        let pre_syms = pre_push.symbols.as_deref().unwrap();
        // No Elsewhere(NoDefinition) copy constructor may be listed.
        assert!(
            pre_syms.iter().all(|s| !matches!(s.emission, Emission::Elsewhere(_))),
            "compat={compat}: undefined local-class copy ctor must be omitted: {pre_syms:?}"
        );
        assert!(
            pre_syms.iter().all(|s| !s.name.contains("RKS")),
            "compat={compat}: _Guard(const _Guard&) mangling must not appear: {pre_syms:?}"
        );

        // Enclosing function has member_key = None; ctor and dtor have distinct Some keys.
        let own = pre_syms.iter().find(|s| s.variant == V::Ordinary).unwrap();
        assert!(own.member_key.is_none(), "enclosing function direct symbol uses member_key=None");
        let c1 = pre_syms.iter().find(|s| s.variant == V::C1).unwrap();
        let c2 = pre_syms.iter().find(|s| s.variant == V::C2).unwrap();
        let d1 = pre_syms.iter().find(|s| s.variant == V::D1).unwrap();
        let d2 = pre_syms.iter().find(|s| s.variant == V::D2).unwrap();
        assert!(c1.member_key.is_some() && c1.member_key == c2.member_key);
        assert!(d1.member_key.is_some() && d1.member_key == d2.member_key);
        assert_ne!(c1.member_key, d1.member_key);
        // Member keys must not leak unnormalized "legacy" spelling or raw mangled text.
        for s in pre_syms {
            if let Some(mk) = &s.member_key {
                assert!(!mk.windows(6).any(|w| w == b"legacy"), "legacy leaked into member_key");
                assert!(!mk.windows(2).any(|w| w == b"_Z"), "mangled text leaked into member_key");
            }
        }

        // Exact 1-to-1 pre vs post match under both NamespaceRename and DeclIdentityMove.
        assert_pre_post_match(pre_push, post_push, "min-guard rename");
        assert_pre_post_match(pre_move_push, post_push, "min-guard move");

        // nm parity against clang++-19 / clang++-22 (-std=c++17 -O0 -c).
        let obj = dir.join(format!("min_{compat}.o"));
        let clang_syms = clang_nm_cpp17(&path, &obj, compat);
        let kiln_all: BTreeSet<&str> = pre_rename
            .entities
            .iter()
            .filter_map(|e| e.symbols.as_deref().ok())
            .flatten()
            .map(|s| s.name.as_ref())
            .collect();
        for (sym, kind) in &clang_syms {
            if matches!(kind, 'T' | 'W') && sym.starts_with("_Z") {
                assert!(
                    kiln_all.contains(sym.as_str()),
                    "compat={compat}: clang emitted {kind} {sym} missing from kiln"
                );
            }
        }
        assert!(
            !clang_syms.keys().any(|s| s.contains("_Guard") && s.contains("RKS")),
            "compat={compat}: clang object must not contain or reference _Guard(const _Guard&)"
        );
    }
}

fn find_guard_entity(tu: &TuLinkage) -> &LinkageEntity {
    tu.entities
        .iter()
        .find(|e| {
            e.symbols.as_deref().is_ok_and(|syms| syms.iter().any(|s| s.name.contains("_Guard")))
        })
        .expect("expected _Guard-bearing vector entity")
}

/// Real `<vector>` repro (`-std=c++17`): `std::vector<legacy::S>::push_back`
/// instantiates `_M_realloc_append` with libstdc++'s local `struct _Guard`
/// whose private `_Guard(const _Guard&);` is never defined or used.
#[test]
fn wp5388_std_vector_repro_nm_parity_and_move_stability() {
    const PRE: &str = "#include <vector>
namespace legacy { struct S { int x; }; }
void use() { std::vector<legacy::S> v; v.push_back({1}); }
";
    let post_src = PRE.replace("legacy", "acme");
    let dir = scratch::scratch("wp5388-std-vector");
    let path = dir.join("unit.cpp");
    std::fs::write(&path, PRE).unwrap();

    for compat in [19, 22] {
        let pre = parse_cpp17(&path, compat, None, |fe| linkage_names(fe, Some(RENAME)));
        let mut overlay = Overlay::new();
        overlay.replace(&path, Arc::from(post_src.as_bytes())).unwrap();
        let post = parse_cpp17(&path, compat, Some(overlay), |fe| linkage_names(fe, None));

        let pre_guard = find_guard_entity(&pre);
        let post_guard = find_guard_entity(&post);

        let pre_syms = pre_guard.symbols.as_deref().unwrap();
        assert!(
            pre_syms
                .iter()
                .filter(|s| s.name.contains("_Guard"))
                .all(|s| !matches!(s.emission, Emission::Elsewhere(_))),
            "compat={compat}: _Guard must have zero Elsewhere(NoDefinition) symbols: {pre_syms:?}"
        );
        assert_pre_post_match(pre_guard, post_guard, "std::vector _Guard entity");

        // nm parity against clang++-19 / clang++-22 (-std=c++17 -O0 -c).
        let obj = dir.join(format!("vec_{compat}.o"));
        let clang_syms = clang_nm_cpp17(&path, &obj, compat);
        let kiln_all: BTreeSet<&str> = pre
            .entities
            .iter()
            .filter_map(|e| e.symbols.as_deref().ok())
            .flatten()
            .map(|s| s.name.as_ref())
            .collect();
        for (sym, kind) in &clang_syms {
            if matches!(kind, 'T' | 'W') && sym.starts_with("_Z") {
                assert!(
                    kiln_all.contains(sym.as_str()),
                    "compat={compat}: clang emitted {kind} {sym} missing from kiln"
                );
            }
            if sym.contains("_Guard") {
                assert_ne!(
                    *kind, 'U',
                    "compat={compat}: clang must not reference undefined _Guard symbol {sym}"
                );
            }
        }
    }
}

/// Control twins for `[class.local]/2` at compat 19 & 22:
/// - ODR-used undefined local-class member -> `Err(Emission(Unknown::Invalid))`
/// - Virtual undefined local-class member -> `Err(Emission(Unknown::Invalid))`
/// - `[[gnu::used]]` undefined local-class member -> `Err(Emission(Unknown::Invalid))`
/// - `= delete` local-class member -> omitted (`Ok`)
/// - Implicitly-defined / `= default` local-class special members -> emitted (`OnUse(NotUserProvided)`)
/// - Non-local class undefined member -> stays `Elsewhere(NoDefinition)`
/// - Friend function declared in local class -> stays `Elsewhere(NoDefinition)`
/// - Non-template inline function local class (unused omitted; used/virtual refused)
/// - Nested local class inside local class (unused omitted; used refused)
#[test]
#[allow(clippy::too_many_lines)]
fn wp5388_undefined_local_class_member_controls() {
    let dir = scratch::scratch("wp5388-controls");
    let path = dir.join("unit.cpp");

    let run_one = |src: &str, compat: u32| -> TuLinkage {
        std::fs::write(&path, src).unwrap();
        parse(&path, compat, None, &[], |fe| linkage_names(fe, None))
    };

    for compat in [19, 22] {
        // (a) ODR-used undefined local-class member (direct call, copy ctor, address-taken).
        for (label, src) in [
            (
                "direct-call",
                "template <typename T> void f(T) {
  struct L { void missing(); };
  L l; l.missing();
}
void use() { f(1); }",
            ),
            (
                "copy-ctor-call",
                "template <typename T> void f(T) {
  struct L { L() {} L(const L&); };
  L a; L b(a);
}
void use() { f(1); }",
            ),
            (
                "addr-taken",
                "template <typename T> void f(T) {
  struct L { static void missing(); };
  auto p = &L::missing; (void)p;
}
void use() { f(1); }",
            ),
            (
                "virtual-vtable",
                "template <typename T> void f(T) {
  struct L { virtual void v(); };
  L l; (void)l;
}
void use() { f(1); }",
            ),
            (
                "virtual-unconstructed",
                "template <typename T> void f(T) {
  struct L { virtual void v(); };
  (void)sizeof(L);
}
void use() { f(1); }",
            ),
            (
                "gnu-used",
                "template <typename T> void f(T) {
  struct L { [[gnu::used]] void keep(); };
  L l; (void)l;
}
void use() { f(1); }",
            ),
        ] {
            let tu = run_one(src, compat);
            let f_ent = row(&tu, "f");
            assert_eq!(
                f_ent.symbols,
                Err(LinkageUnknown::Emission(Unknown::Invalid)),
                "compat={compat} {label}: obligated undefined local-class member must refuse with Unknown::Invalid"
            );
        }

        // (b) `= delete` local-class member produces no symbol.
        {
            let src = "template <typename T> void f(T) {
  struct L { L() {} L(const L&) = delete; };
  L l; (void)l;
}
void use() { f(1); }";
            let tu = run_one(src, compat);
            let f_ent = row(&tu, "f");
            let syms = f_ent.symbols.as_deref().unwrap();
            assert!(syms.iter().all(|s| !s.name.contains("RKS")));
            assert!(syms.iter().all(|s| !matches!(s.emission, Emission::Elsewhere(_))));
        }

        // (c) Implicitly-defined and `= default` special members of local classes are emitted.
        {
            let src = "struct NonTrivial { NonTrivial() {} NonTrivial(const NonTrivial&) {} ~NonTrivial() {} };
template <typename T> void f(T) {
  struct L {
    NonTrivial nt;
    L() = default;
    L(const L&) = default;
    ~L() = default;
  };
  L a; L b(a); (void)b;
}
void use() { f(1); }";
            let tu = run_one(src, compat);
            let f_ent = row(&tu, "f");
            let syms = f_ent.symbols.as_deref().unwrap();
            let ctors: Vec<_> = syms.iter().filter(|s| s.variant == V::C1).collect();
            assert_eq!(ctors.len(), 2, "expected default ctor + copy ctor C1: {syms:?}");
            assert_ne!(ctors[0].member_key, ctors[1].member_key);
            assert!(ctors.iter().all(|s| s.emission == Emission::OnUse(OnUse::NotUserProvided)));
            let dtors: Vec<_> = syms.iter().filter(|s| s.variant == V::D1).collect();
            assert_eq!(dtors.len(), 1);
            assert_eq!(dtors[0].emission, Emission::OnUse(OnUse::NotUserProvided));
        }

        // (d) Undefined NON-local class members (and nested non-local class) MUST stay Elsewhere(NoDefinition).
        {
            let src = "struct NonLocal {
  void missing();
  struct Inner { void inner_missing(); };
};
void use(NonLocal& x, NonLocal::Inner& y) { x.missing(); y.inner_missing(); }";
            let tu = run_one(src, compat);
            assert_eq!(
                row(&tu, "NonLocal::missing").emission,
                Emission::Elsewhere(Elsewhere::NoDefinition)
            );
            assert_eq!(
                row(&tu, "NonLocal::Inner::inner_missing").emission,
                Emission::Elsewhere(Elsewhere::NoDefinition)
            );
        }

        // (e) Friend function declared inside a local class is NOT a local-class member: stays Elsewhere(NoDefinition).
        {
            let src = "void external_friend();
inline void f() {
  struct L { friend void ::external_friend(); };
  L l; (void)l;
}
void use() { f(); }";
            let tu = run_one(src, compat);
            assert!(row(&tu, "f").symbols.is_ok());
            assert_eq!(
                row(&tu, "external_friend").emission,
                Emission::Elsewhere(Elsewhere::NoDefinition)
            );
        }

        // (f) Local class in a NON-template inline function: unused omitted; used & virtual refused.
        {
            let ok_src = "inline void f() {
  struct L { L() {} ~L() {} private: L(const L&); };
  L l;
}
void use() { f(); }";
            let tu = run_one(ok_src, compat);
            let syms = row(&tu, "f").symbols.as_deref().unwrap();
            assert!(syms.iter().all(|s| !matches!(s.emission, Emission::Elsewhere(_))));
            assert!(syms.iter().any(|s| s.variant == V::C1 && s.member_key.is_some()));
            assert!(syms.iter().any(|s| s.variant == V::D1 && s.member_key.is_some()));

            let used_src = "inline void f() {
  struct L { L() {} L(const L&); };
  L a; L b(a); (void)b;
}
void use() { f(); }";
            let tu_used = run_one(used_src, compat);
            assert_eq!(row(&tu_used, "f").symbols, Err(LinkageUnknown::Emission(Unknown::Invalid)));

            let virt_src = "inline void f() {
  struct L { virtual void v(); };
  L l; (void)l;
}
void use() { f(); }";
            let tu_virt = run_one(virt_src, compat);
            assert_eq!(row(&tu_virt, "f").symbols, Err(LinkageUnknown::Emission(Unknown::Invalid)));
        }

        // (g) Class nested inside a local class: unused omitted, used refused.
        {
            let ok_src = "inline void f() {
  struct A { struct B { void ok() {} void unused(); }; };
  A::B b; b.ok();
}
void use() { f(); }";
            let tu = run_one(ok_src, compat);
            let syms = row(&tu, "f").symbols.as_deref().unwrap();
            assert!(syms.iter().all(|s| !matches!(s.emission, Emission::Elsewhere(_))));

            let bad_src = "inline void f() {
  struct A { struct B { void missing(); }; };
  A::B b; b.missing();
}
void use() { f(); }";
            let tu_bad = run_one(bad_src, compat);
            assert_eq!(row(&tu_bad, "f").symbols, Err(LinkageUnknown::Emission(Unknown::Invalid)));
        }
    }
}

/// Per-member identity uniqueness and pre/post move stability across overloaded
/// local-class constructors, copy ctor, dtor, overloaded methods, sibling
/// same-named local classes, unnamed local structs, and static locals.
#[test]
fn wp5388_member_key_uniqueness_and_move_stability() {
    const PRE: &str = "namespace std_like {
  template <typename T> void push(T v) {
    static int s1 = 1;
    static int s2 = 2;
    (void)s1; (void)s2;
    {
      struct _Guard {
        _Guard(T*) {}
        _Guard(T*, int) {}
        _Guard(const _Guard&) {}
        ~_Guard() {}
        void m(T*) {}
        void m(const T*) {}
        void m(int) const { static int s1 = 3; (void)s1; }
        operator int() const { return 0; }
      };
      _Guard g1(&v);
      _Guard g2(&v, 1);
      _Guard g3(g1);
      g1.m(&v);
      const T cv = v;
      g1.m(&cv);
      g1.m(1);
      int k = g1; (void)k;
    }
    {
      struct _Guard {
        _Guard(T*) {}
      };
      _Guard g(&v);
    }
    struct { void f() {} } u1; u1.f();
    struct { void f() {} } u2; u2.f();
  }
}
namespace legacy { struct S { int x; }; }
void use() { std_like::push(legacy::S{1}); }
";
    let post_src = PRE.replace("legacy", "acme");
    let dir = scratch::scratch("wp5388-member-keys");
    let path = dir.join("unit.cpp");
    std::fs::write(&path, PRE).unwrap();

    for compat in [19, 22] {
        let (pre_rename, pre_move) = parse_cpp17(&path, compat, None, |fe| {
            let ast = fe.ast;
            let legacy_ns = ast
                .lookup_local(ast.tu, DeclName::ident(ast.symbols().get("legacy").unwrap()))
                .single()
                .unwrap();
            let s_decl = ast
                .lookup_local(legacy_ns, DeclName::ident(ast.symbols().get("S").unwrap()))
                .single()
                .unwrap();
            let mv = DeclIdentityMove::new(ast, fe.sm, RENAME, &[s_decl], &[]).unwrap();
            (linkage_names(fe, Some(RENAME)), linkage_names_after_move(fe, &mv))
        });

        let mut overlay = Overlay::new();
        overlay.replace(&path, Arc::from(post_src.as_bytes())).unwrap();
        let post = parse_cpp17(&path, compat, Some(overlay), |fe| linkage_names(fe, None));

        let pre_push = row(&pre_rename, "std_like::push");
        let pre_move_push = row(&pre_move, "std_like::push");
        let post_push = row(&post, "std_like::push");

        // Every (member_key, variant) pair is unique and matches 1-to-1 across pre/post.
        assert_pre_post_match(pre_push, post_push, "overloads-rename");
        assert_pre_post_match(pre_move_push, post_push, "overloads-move");

        let syms = pre_push.symbols.as_deref().unwrap();
        // Distinct C1 constructors across _Guard#0 overloads, _Guard#1, and unnamed structs (u1, u2):
        // every C1 row has a unique Some(member_key), and at least the 4 explicit _Guard ctors are present.
        let c1_rows: Vec<_> = syms.iter().filter(|s| s.variant == V::C1).collect();
        let c1_keys: BTreeSet<_> = c1_rows.iter().map(|s| s.member_key.clone()).collect();
        assert_eq!(c1_keys.len(), c1_rows.len(), "every C1 ctor must have a distinct member_key");
        assert!(c1_keys.len() >= 6, "expected >=6 distinct C1 member_keys: {syms:?}");
        assert!(c1_keys.iter().all(Option::is_some));

        // 3 distinct static locals: enclosing `s1`, enclosing `s2`, and nested `_Guard::m(int)::s1` (scoped under _Guard::m).
        let sl_rows: Vec<_> = syms.iter().filter(|s| s.variant == V::StaticLocal).collect();
        let sl_keys: BTreeSet<_> = sl_rows.iter().map(|s| s.member_key.clone()).collect();
        assert_eq!(sl_rows.len(), 3, "expected 3 StaticLocal rows: {sl_rows:?}");
        assert_eq!(sl_keys.len(), 3, "expected 3 distinct StaticLocal member_keys");

        // Enclosing function (None) + 3 m() overloads + operator int() + 2 unnamed f() = 7 distinct Ordinary keys.
        let ord_keys: BTreeSet<_> = syms
            .iter()
            .filter(|s| s.variant == V::Ordinary)
            .map(|s| s.member_key.clone())
            .collect();
        assert_eq!(ord_keys.len(), 7, "expected 7 distinct Ordinary member_keys: {syms:?}");
        assert!(ord_keys.contains(&None));
    }
}

fn parse_with_std<R: Send>(
    path: &Path,
    std_flag: &str,
    compat: u32,
    check: impl FnOnce(&kiln_driver::front_end::FrontEnd<'_, '_>) -> R + Send,
) -> R {
    let args = [
        std_flag.to_owned(),
        "-fsyntax-only".into(),
        format!("-fclang-compat={compat}"),
        path.to_str().unwrap().to_owned(),
    ];
    let mut opts = kiln_driver::front_end::FrontEndOptions::default();
    opts.static_init_facts = true;
    let report = kiln_driver::front_end::run_front_end("kiln++", &args, opts, check).unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    report.value.unwrap()
}

fn assert_all_ok_groups_unique(tu: &TuLinkage, label: &str) -> usize {
    let mut ok_count = 0usize;
    for e in &tu.entities {
        let Ok(syms) = e.symbols.as_deref() else { continue };
        ok_count += 1;
        let mut seen = std::collections::HashSet::with_capacity(syms.len());
        for s in syms {
            assert!(
                seen.insert((s.member_key.as_deref(), s.variant)),
                "{label}: duplicate (member_key, variant) in {}: {s:?} (all rows: {syms:?})",
                e.qualified_name
            );
        }
    }
    ok_count
}

fn assert_ostream_dtor_thunks_unique(tu: &TuLinkage, label: &str) {
    let dtor = tu
        .entities
        .iter()
        .find(|e| {
            e.symbols
                .as_deref()
                .is_ok_and(|syms| syms.iter().any(|s| s.name.as_ref() == "_ZTv0_n24_NSoD1Ev"))
        })
        .unwrap_or_else(|| panic!("{label}: missing std::basic_ostream<char>::~basic_ostream"));
    let syms = dtor.symbols.as_deref().unwrap();
    let d1: Vec<_> = syms.iter().filter(|s| s.name.as_ref() == "_ZTv0_n24_NSoD1Ev").collect();
    let d0: Vec<_> = syms.iter().filter(|s| s.name.as_ref() == "_ZTv0_n24_NSoD0Ev").collect();
    assert_eq!(d1.len(), 1, "{label}: expected _ZTv0_n24_NSoD1Ev exactly once, got {d1:?}");
    assert_eq!(d0.len(), 1, "{label}: expected _ZTv0_n24_NSoD0Ev exactly once, got {d0:?}");
    assert_eq!(d1[0].variant, V::Thunk);
    assert_eq!(d0[0].variant, V::Thunk);
    assert!(d1[0].member_key.is_some());
    assert!(d0[0].member_key.is_some());
    assert_ne!(d1[0].member_key, d0[0].member_key);
}

/// Virtual-base destructor thunks are deduplicated so every `Ok` group in
/// `<iostream>` has unique `(member_key, variant)` rows across `-std=c++17` /
/// `-std=c++20` and compat 19 / 22, while distinct thunks (different `this` or
/// `return` adjustments, D1 vs D0) remain distinct with separate `member_key`s.
#[test]
fn wp5388_iostream_thunk_dedup_and_distinct_thunks() {
    let dir = scratch::scratch("wp5388-iostream-thunks");
    let io_path = dir.join("io.cpp");
    std::fs::write(&io_path, "#include <iostream>\nint main() { std::cout << 1; }\n").unwrap();

    for std_flag in ["-std=c++17", "-std=c++20"] {
        for compat in [19, 22] {
            let label = format!("iostream {std_flag} compat={compat}");
            let tu = parse_with_std(&io_path, std_flag, compat, |fe| linkage_names(fe, None));
            let ok_groups = assert_all_ok_groups_unique(&tu, &label);
            assert!(ok_groups > 0, "{label}: expected Ok groups");
            assert_ostream_dtor_thunks_unique(&tu, &label);
        }
    }

    // Distinct thunks (virtual base + non-virtual secondary base + covariant return)
    // must all be preserved with distinct member_keys and match clang nm parity.
    let multi_path = dir.join("multi_thunk.cpp");
    std::fs::write(
        &multi_path,
        "struct VBase { int v = 0; virtual ~VBase(); virtual VBase* clone(); };
VBase::~VBase() {}
VBase* VBase::clone() { return this; }
struct Other { int o = 0; virtual ~Other(); virtual int tag(); };
Other::~Other() {}
int Other::tag() { return 1; }
struct Mid : virtual VBase { int m = 0; ~Mid() override; };
Mid::~Mid() {}
struct Derived : Other, Mid {
  int d = 0;
  ~Derived() override;
  Derived* clone() override;
  int tag() override;
};
Derived::~Derived() {}
Derived* Derived::clone() { return this; }
int Derived::tag() { return 2; }
",
    )
    .unwrap();

    for compat in [19, 22] {
        let label = format!("multi-thunk compat={compat}");
        let tu = parse_with_std(&multi_path, "-std=c++17", compat, |fe| linkage_names(fe, None));
        assert_all_ok_groups_unique(&tu, &label);

        let obj = dir.join(format!("multi_{compat}.o"));
        let clang_syms = clang_nm_cpp17(&multi_path, &obj, compat);
        let clang_thunks: BTreeSet<&str> = clang_syms
            .iter()
            .filter_map(|(name, kind)| {
                (matches!(kind, 'T' | 'W')
                    && (name.starts_with("_ZTh")
                        || name.starts_with("_ZTv")
                        || name.starts_with("_ZTc")))
                .then_some(name.as_str())
            })
            .collect();
        let kiln_thunks: BTreeSet<&str> = tu
            .entities
            .iter()
            .filter_map(|e| e.symbols.as_deref().ok())
            .flatten()
            .filter(|s| s.variant == V::Thunk)
            .map(|s| s.name.as_ref())
            .collect();
        assert_eq!(
            kiln_thunks, clang_thunks,
            "{label}: Kiln thunk set must match clang nm exactly"
        );
        // Covariant return thunk (_ZTc) is preserved with a distinct Some(member_key).
        let clone_thunks: Vec<_> = row(&tu, "Derived::clone")
            .symbols
            .as_deref()
            .unwrap()
            .iter()
            .filter(|s| s.variant == V::Thunk)
            .collect();
        assert_eq!(
            clone_thunks.len(),
            1,
            "{label}: expected 1 covariant return thunk: {clone_thunks:?}"
        );
        assert!(clone_thunks[0].name.starts_with("_ZTc"));
        assert!(clone_thunks[0].member_key.is_some());
        // Derived::~Derived has both a non-virtual base thunk (_ZTh) and a virtual-base
        // thunk (_ZTv), each with D1 and D0 variants (4 distinct thunks total).
        let derived_dtor = row(&tu, "Derived::~Derived");
        let dtor_thunks: Vec<_> = derived_dtor
            .symbols
            .as_deref()
            .unwrap()
            .iter()
            .filter(|s| s.variant == V::Thunk)
            .collect();
        assert_eq!(
            dtor_thunks.len(),
            4,
            "{label}: expected 4 distinct thunks on Derived::~Derived, got {dtor_thunks:?}"
        );
        let dtor_keys: BTreeSet<_> = dtor_thunks.iter().map(|s| s.member_key.clone()).collect();
        assert_eq!(dtor_keys.len(), 4);
    }
}

/// Heavy libstdc++ translation unit (`<vector>`, `<map>`, `<regex>`,
/// `<iostream>`, `<sstream>`, `<fstream>`): every `Ok` entity group guarantees
/// unique `(member_key, variant)` across `-std=c++17` / `-std=c++20` and
/// compat 19 / 22.
#[test]
fn wp5388_heavy_libstdcxx_member_key_uniqueness() {
    let dir = scratch::scratch("wp5388-heavy-libstdcxx");
    let path = dir.join("heavy.cpp");
    std::fs::write(
        &path,
        "#include <fstream>
#include <iostream>
#include <map>
#include <regex>
#include <sstream>
#include <vector>

int main() {
  std::vector<int> v;
  v.push_back(1);
  std::map<int, int> m;
  m[1] = 2;
  std::regex re(\"a+\");
  std::ostringstream oss;
  oss << v.size() << m[1] << std::regex_match(\"aaa\", re);
  std::ifstream ifs;
  (void)ifs.is_open();
  std::cout << oss.str() << '\\n';
  return 0;
}
",
    )
    .unwrap();

    for std_flag in ["-std=c++17", "-std=c++20"] {
        for compat in [19, 22] {
            let label = format!("heavy-libstdcxx {std_flag} compat={compat}");
            let tu = parse_with_std(&path, std_flag, compat, |fe| linkage_names(fe, None));
            let ok_groups = assert_all_ok_groups_unique(&tu, &label);
            assert!(ok_groups > 100, "{label}: expected >100 Ok groups, got {ok_groups}");
            assert_ostream_dtor_thunks_unique(&tu, &label);
        }
    }
}
