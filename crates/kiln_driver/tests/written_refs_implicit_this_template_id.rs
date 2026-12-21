//! WP-5492: member function template-ids with non-dependent explicit template
//! arguments called through implicit or explicit `this` (or another
//! type-dependent object) inside a class template ([temp.dep.expr]/3, /5;
//! spec/ast.md §18.9.4; spec/sema-templates.md). Reduced from real code.
//!
//! Covers:
//! - implicit `this` (`auto &r = getAnalysis<Info>()`, `getAnalysis<Info>()`,
//!   `B ? getAnalysis<Info>() : 0`), qualified base (`Pass::getAnalysis<Info>()`,
//!   `FunctionPass::getAnalysis<Info>()`), and explicit `this->getAnalysis<Info>()`,
//! - explicit `(*this).getAnalysis<Info>()` and dependent object reference
//!   `o.getAnalysis<Info>()`, plus nested template-in-template patterns,
//! - no-miss controls (`plain()`, `sget<Info>()`, non-template class member
//!   template, explicit non-dependent object `p.getAnalysis<Info>()`) and
//!   dependent-argument siblings (`getAnalysis<U>()`, `getAnalysis<V>()`, pack
//!   `<Ts...>`),
//! - uninstantiated patterns and multiple specializations (`Common<false>`,
//!   `Common<true>`),
//! - multi-level inheritance (`FunctionPass : Pass`), `using`-declarations,
//!   overloaded member function templates (arity, `const`/non-`const`, and
//!   `const &`/`&&` ref-qualifiers), dependent base alongside non-dependent
//!   base, dependent base template (`DepBaseTmpl<B>`), and a base that is the
//!   current instantiation (`A<T>::D : A<T>`),
//! - lambdas, default member initializers, default arguments, `decltype`,
//!   `noexcept`, and C++20 `requires`-expressions,
//! - exact full-set row assertions in both keys-off and keys-on modes with zero
//!   `spec-miss` and no spurious `routes=none` on dependent pattern entries,
//! - PCH snapshot and C++20 module-image round-trips matching textual output,
//! - diagnostics for late-declared base/member templates, derived hiding,
//!   inaccessible base members (including friend specializations), deleted base
//!   members, and explicit specializations removing the base.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scratch::scratch;

const TARGET: &str = "--target=aarch64-unknown-linux-gnu";

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run_kiln(dir: &Path, args: &[&str]) -> Out {
    let o = Command::new(kilnpp())
        .arg(TARGET)
        .args(args)
        .current_dir(dir)
        .env("KILN_SNAP_TIMING", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: without_discard_marks(&String::from_utf8_lossy(&o.stdout)),
        stderr,
    }
}

fn without_discard_marks(dump: &str) -> String {
    let mut out = String::with_capacity(dump.len());
    for l in dump.lines() {
        if !l.contains(" discarded-only=") && !l.starts_with("census-discarded-only-") {
            out.push_str(l);
            out.push('\n');
        }
    }
    out
}

fn dump_both_modes(name: &str, std_flag: &str, src: &str) -> (String, String) {
    let dir = scratch(name);
    std::fs::write(dir.join("t.cpp"), src).unwrap();
    let no_keys = run_kiln(&dir, &[std_flag, "-fsyntax-only", "-fkiln-dump-written-refs", "t.cpp"]);
    assert_eq!(no_keys.code, 0, "no-keys failed:\n{}", no_keys.stderr);
    let with_keys = run_kiln(
        &dir,
        &[
            std_flag,
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "t.cpp",
        ],
    );
    assert_eq!(with_keys.code, 0, "with-keys failed:\n{}", with_keys.stderr);
    (no_keys.stdout, with_keys.stdout)
}

fn assert_no_spec_miss(dump: &str, ctx: &str) {
    for line in dump.lines() {
        assert!(!line.starts_with("spec-miss "), "{ctx}: unexpected spec-miss: {line}\n{dump}");
    }
}

/// Exact full-set comparison of every row naming one of `names` (matching
/// `  '<name>' ` in the written-refs dump). Rules out missing pattern, `def=`,
/// or `spec=` rows and any spurious `routes=none` on dependent pattern entries.
fn assert_exact_named_rows(dump: &str, names: &[&str], expected: &[&str], ctx: &str) {
    let actual: Vec<&str> = dump
        .lines()
        .filter(|line| {
            names.iter().any(|name| line.contains(&format!("  '{name}' ")))
                && !line.starts_with("keys  ")
        })
        .collect();
    assert_eq!(
        actual, expected,
        "{ctx}: exact row set mismatch for {names:?}\n--- full dump ---\n{dump}"
    );
}

#[test]
fn reduced_forms_and_controls() {
    let src = "\
struct Info { int get(int f); };
struct Pass {
  template <class T> T &getAnalysis() const;
  template <class... Ts> Info &getPack() const;
  Info &plain() const;
  template <class T> static T &sget();
};
struct FunctionPass : Pass {};
struct NonTemplate : FunctionPass {
  int c5(int f) { return getAnalysis<Info>().get(f); }
  int c6(Pass &p, int f) { return p.getAnalysis<Info>().get(f); }
};
template <bool B> struct Common : FunctionPass {
  int a(int f) { auto &r = getAnalysis<Info>(); return r.get(f); }
  int b(int f) { return getAnalysis<Info>().get(f); }
  int c(int f) { return this->getAnalysis<Info>().get(f); }
  int d(int f) { return B ? getAnalysis<Info>().get(f) : 0; }
  int q1(int f) { return Pass::getAnalysis<Info>().get(f); }
  int q2(int f) { return FunctionPass::getAnalysis<Info>().get(f); }
  int c1(int f) { return plain().get(f); }
  int c3(int f) { return sget<Info>().get(f); }
};
template <class U> struct DepArg : FunctionPass {
  int g(int f) { return getAnalysis<U>().get(f); }
  template <class V> int h(int f) { return getAnalysis<V>().get(f); }
};
template <class... Ts> struct PackArg : FunctionPass {
  int p(int f) { return getPack<Ts...>().get(f); }
};
int use(int f) {
  NonTemplate nt; Pass p;
  Common<false> x; Common<true> y;
  DepArg<Info> z; PackArg<Info> pk;
  return nt.c5(f) + nt.c6(p, f)
       + x.a(f) + x.b(f) + x.c(f) + x.d(f) + x.q1(f) + x.q2(f) + x.c1(f) + x.c3(f)
       + y.a(f) + y.b(f) + y.c(f) + y.d(f)
       + z.g(f) + z.h<Info>(f) + pk.p(f);
}
";
    let expected = &[
        "10:26-10:37  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 in=NonTemplate::c5@10:7 routes=none",
        "11:37-11:48  member  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 in=NonTemplate::c6@11:7",
        "14:28-14:39  expr  'getAnalysis' -> (dependent) in=Common::r@14:24 def=1",
        "14:28-14:39  expr  'getAnalysis' def=Pass::getAnalysis@3:25",
        "14:28-14:39  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Common<false>::a@14:7 routes=none",
        "14:28-14:39  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Common<true>::a@14:7 routes=none",
        "15:25-15:36  expr  'getAnalysis' -> (dependent) in=Common::b@15:7 def=1",
        "15:25-15:36  expr  'getAnalysis' def=Pass::getAnalysis@3:25",
        "15:25-15:36  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Common<false>::b@15:7 routes=none",
        "15:25-15:36  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Common<true>::b@15:7 routes=none",
        "16:31-16:42  member  'getAnalysis' -> (dependent) in=Common::c@16:7 def=1",
        "16:31-16:42  member  'getAnalysis' def=Pass::getAnalysis@3:25",
        "16:31-16:42  member  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Common<false>::c@16:7 naming=Common<false>@13:26",
        "16:31-16:42  member  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Common<true>::c@16:7 naming=Common<true>@13:26",
        "17:29-17:40  expr  'getAnalysis' -> (dependent) in=Common::d@17:7 def=1",
        "17:29-17:40  expr  'getAnalysis' def=Pass::getAnalysis@3:25",
        "17:29-17:40  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Common<false>::d@17:7 routes=none",
        "17:29-17:40  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Common<true>::d@17:7 routes=none",
        "18:32-18:43  expr  'getAnalysis' -> (dependent) q=18:26 in=Common::q1@18:7 def=1",
        "18:32-18:43  expr  'getAnalysis' def=Pass::getAnalysis@3:25",
        "18:32-18:43  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Common<false>::q1@18:7",
        "19:40-19:51  expr  'getAnalysis' -> (dependent) q=19:26 in=Common::q2@19:7 def=1",
        "19:40-19:51  expr  'getAnalysis' def=Pass::getAnalysis@3:25",
        "19:40-19:51  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Common<false>::q2@19:7 naming=FunctionPass@8:8",
        "20:26-20:31  expr  'plain' -> Pass::plain@5:9 in=Common::c1@20:7 would-be-dep routes=none",
        "21:26-21:30  expr  'sget' -> Pass::sget<Info>@6:32 found=Pass::sget@6:32 in=Common::c3@21:7 would-be-dep routes=none",
        "24:25-24:36  expr  'getAnalysis' -> (dependent) in=DepArg::g@24:7 def=1",
        "24:25-24:36  expr  'getAnalysis' def=Pass::getAnalysis@3:25",
        "24:25-24:36  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=DepArg<Info>::g@24:7 routes=none",
        "25:44-25:55  expr  'getAnalysis' -> (dependent) in=DepArg::h@25:26 def=1",
        "25:44-25:55  expr  'getAnalysis' def=Pass::getAnalysis@3:25",
        "25:44-25:55  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=DepArg<Info>::h<Info>@25:26 routes=none",
        "28:25-28:32  expr  'getPack' -> (dependent) in=PackArg::p@28:7 def=1",
        "28:25-28:32  expr  'getPack' def=Pass::getPack@4:32",
        "28:25-28:32  expr  'getPack' -> Pass::getPack<Info>@4:32 found=Pass::getPack@4:32 spec=PackArg<Info>::p@28:7 routes=none",
    ];
    let (nk, wk) = dump_both_modes("wp5492-reduced", "-std=c++17", src);
    for (mode, dump) in [("no-keys", &nk), ("with-keys", &wk)] {
        assert_no_spec_miss(dump, &format!("reduced ({mode})"));
        assert_exact_named_rows(
            dump,
            &["getAnalysis", "getPack", "plain", "sget"],
            expected,
            &format!("reduced ({mode})"),
        );
    }
}

#[test]
fn uninstantiated_pattern_has_no_spec_rows_or_routes() {
    let src = "\
struct Info { int get(int f); };
struct Pass {
  template <class T> T &getAnalysis() const;
};
struct FunctionPass : Pass {};
template <bool B> struct Common : FunctionPass {
  int a(int f) { return getAnalysis<Info>().get(f); }
  int b(int f) { return this->getAnalysis<Info>().get(f); }
  int c(int f) { return Pass::getAnalysis<Info>().get(f); }
};
";
    let expected = &[
        "7:25-7:36  expr  'getAnalysis' -> (dependent) in=Common::a@7:7 def=1",
        "7:25-7:36  expr  'getAnalysis' def=Pass::getAnalysis@3:25",
        "8:31-8:42  member  'getAnalysis' -> (dependent) in=Common::b@8:7 def=1",
        "8:31-8:42  member  'getAnalysis' def=Pass::getAnalysis@3:25",
        "9:31-9:42  expr  'getAnalysis' -> (dependent) q=9:25 in=Common::c@9:7 def=1",
        "9:31-9:42  expr  'getAnalysis' def=Pass::getAnalysis@3:25",
    ];
    let (nk, wk) = dump_both_modes("wp5492-uninst", "-std=c++17", src);
    for (mode, dump) in [("no-keys", &nk), ("with-keys", &wk)] {
        assert_no_spec_miss(dump, &format!("uninst ({mode})"));
        assert_exact_named_rows(dump, &["getAnalysis"], expected, &format!("uninst ({mode})"));
    }
}

const VARIANTS_SRC: &str = "\
struct Info { int get(int f); };
struct Pass {
  template <class T> T &getAnalysis() const;
  template <class T> T &ov(int) const;
  template <class T> T &ov(int, int);
};
struct FunctionPass : Pass {};
struct OtherBase { int tag; };

template <class T> struct WithDepBase : FunctionPass, T {
  int f1(int x) { return getAnalysis<Info>().get(x); }
  int f2(int x) { return this->getAnalysis<Info>().get(x); }
  int f3(int x) { return Pass::getAnalysis<Info>().get(x); }
};

template <bool B> struct UsingDecl : FunctionPass {
  using Pass::getAnalysis;
  int f(int x) { return getAnalysis<Info>().get(x); }
};

template <bool B> struct Overloaded : FunctionPass {
  int f(int x) { return ov<Info>(x).get(x) + ov<Info>(x, x).get(x); }
  int fc(int x) const { return ov<Info>(x).get(x); }
};

template <bool B> struct ExplicitObj : FunctionPass {
  int f(ExplicitObj &o, int x) { return o.getAnalysis<Info>().get(x); }
  int g(int x) { return (*this).getAnalysis<Info>().get(x); }
};

template <class X> struct Outer {
  template <bool B> struct Inner : FunctionPass {
    int f(int x) { return getAnalysis<Info>().get(x) + this->getAnalysis<Info>().get(x); }
  };
};

template <bool B> struct DepBaseTmpl {
  template <class T> T &getAnalysis() const;
};
template <bool B> struct DepDerivedTmpl : DepBaseTmpl<B> {
  int f(int x) { return this->template getAnalysis<Info>().get(x); }
};

int use(int x) {
  WithDepBase<OtherBase> d;
  UsingDecl<false> u;
  Overloaded<false> o;
  ExplicitObj<false> e;
  Outer<int>::Inner<false> n;
  DepDerivedTmpl<false> db;
  return d.f1(x) + d.f2(x) + d.f3(x)
       + u.f(x) + o.f(x) + o.fc(x)
       + e.f(e, x) + e.g(x)
       + n.f(x) + db.f(x);
}
";

#[test]
fn inheritance_overloads_dependent_bases_and_explicit_objects() {
    let expected = &[
        "11:26-11:37  expr  'getAnalysis' -> (dependent) in=WithDepBase::f1@11:7 def=1+base",
        "11:26-11:37  expr  'getAnalysis' def=Pass::getAnalysis@3:25",
        "11:26-11:37  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=WithDepBase<OtherBase>::f1@11:7 routes=incomplete",
        "12:32-12:43  member  'getAnalysis' -> (dependent) in=WithDepBase::f2@12:7 def=1+base",
        "12:32-12:43  member  'getAnalysis' def=Pass::getAnalysis@3:25",
        "12:32-12:43  member  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=WithDepBase<OtherBase>::f2@12:7 naming=WithDepBase<OtherBase>@10:27",
        "13:32-13:43  expr  'getAnalysis' -> (dependent) q=13:26 in=WithDepBase::f3@13:7 def=1",
        "13:32-13:43  expr  'getAnalysis' def=Pass::getAnalysis@3:25",
        "13:32-13:43  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=WithDepBase<OtherBase>::f3@13:7",
        "17:15-17:26  using-decl  'getAnalysis' -> Pass::getAnalysis@3:25 q=17:9 in=UsingDecl::getAnalysis@17:15",
        "18:25-18:36  expr  'getAnalysis' -> (dependent) in=UsingDecl::f@18:7 def=1",
        "18:25-18:36  expr  'getAnalysis' def=Pass::getAnalysis@3:25 found=UsingDecl::getAnalysis@17:15",
        "18:25-18:36  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=UsingDecl<false>::getAnalysis@17:15 spec=UsingDecl<false>::f@18:7 routes=none",
        "22:25-22:27  expr  'ov' -> (dependent) in=Overloaded::f@22:7 def=2",
        "22:25-22:27  expr  'ov' def=Pass::ov@4:25",
        "22:25-22:27  expr  'ov' def=Pass::ov@5:25",
        "22:25-22:27  expr  'ov' -> Pass::ov<Info>@4:25 found=Pass::ov@4:25 spec=Overloaded<false>::f@22:7 routes=none",
        "22:46-22:48  expr  'ov' -> (dependent) in=Overloaded::f@22:7 def=2",
        "22:46-22:48  expr  'ov' def=Pass::ov@4:25",
        "22:46-22:48  expr  'ov' def=Pass::ov@5:25",
        "22:46-22:48  expr  'ov' -> Pass::ov<Info>@5:25 found=Pass::ov@5:25 spec=Overloaded<false>::f@22:7 routes=none",
        "23:32-23:34  expr  'ov' -> (dependent) in=Overloaded::fc@23:7 def=2",
        "23:32-23:34  expr  'ov' def=Pass::ov@4:25",
        "23:32-23:34  expr  'ov' def=Pass::ov@5:25",
        "23:32-23:34  expr  'ov' -> Pass::ov<Info>@4:25 found=Pass::ov@4:25 spec=Overloaded<false>::fc@23:7 routes=none",
        "27:43-27:54  member  'getAnalysis' -> (dependent) in=ExplicitObj::f@27:7 def=1",
        "27:43-27:54  member  'getAnalysis' def=Pass::getAnalysis@3:25",
        "27:43-27:54  member  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=ExplicitObj<false>::f@27:7 naming=ExplicitObj<false>@26:26",
        "28:33-28:44  member  'getAnalysis' -> (dependent) in=ExplicitObj::g@28:7 def=1",
        "28:33-28:44  member  'getAnalysis' def=Pass::getAnalysis@3:25",
        "28:33-28:44  member  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=ExplicitObj<false>::g@28:7 naming=ExplicitObj<false>@26:26",
        "33:27-33:38  expr  'getAnalysis' -> (dependent) in=Outer::Inner::f@33:9 def=1",
        "33:27-33:38  expr  'getAnalysis' def=Pass::getAnalysis@3:25",
        "33:27-33:38  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Outer<int>::Inner<false>::f@33:9 routes=none",
        "33:62-33:73  member  'getAnalysis' -> (dependent) in=Outer::Inner::f@33:9 def=1",
        "33:62-33:73  member  'getAnalysis' def=Pass::getAnalysis@3:25",
        "33:62-33:73  member  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Outer<int>::Inner<false>::f@33:9 naming=Outer<int>::Inner<false>@32:28",
        "41:40-41:51  template  'getAnalysis' -> (dependent) in=DepDerivedTmpl::f@41:7",
        "41:40-41:51  template  'getAnalysis' -> DepBaseTmpl<false>::getAnalysis<Info>@38:25 found=DepBaseTmpl<false>::getAnalysis@38:25 spec=DepDerivedTmpl<false>::f@41:7 naming=DepDerivedTmpl<false>@40:26",
    ];
    let (nk, wk) = dump_both_modes("wp5492-variants", "-std=c++17", VARIANTS_SRC);
    for (mode, dump) in [("no-keys", &nk), ("with-keys", &wk)] {
        assert_no_spec_miss(dump, &format!("variants ({mode})"));
        assert_exact_named_rows(
            dump,
            &["getAnalysis", "ov"],
            expected,
            &format!("variants ({mode})"),
        );
    }
}

#[test]
fn current_instantiation_base_member_template_id() {
    let src = "\
struct Info { int get(int f); };
template <class T> struct A {
  template <class U> U &g() const;
  template <class U> U &g();
  struct D;
};
template <class T> struct A<T>::D : A<T> {
  int f() { return g<Info>().get(0) + A::template g<Info>().get(0) + A<T>::template g<Info>().get(0); }
  int fc() const { return g<Info>().get(0); }
};
int use() {
  A<int>::D d; const A<int>::D &cd = d;
  A<long>::D d2; const A<long>::D &cd2 = d2;
  return d.f() + cd.fc() + d2.f() + cd2.fc();
}
";
    let expected = &[
        "8:20-8:21  expr  'g' -> (dependent) in=A::D::f@8:7 def=2",
        "8:20-8:21  expr  'g' def=A::g@3:25",
        "8:20-8:21  expr  'g' def=A::g@4:25",
        "8:20-8:21  expr  'g' -> A<int>::g<Info>@4:25 found=A<int>::g@4:25 spec=A<int>::D::f@8:7 routes=none",
        "8:20-8:21  expr  'g' -> A<long>::g<Info>@4:25 found=A<long>::g@4:25 spec=A<long>::D::f@8:7 routes=none",
        "8:51-8:52  expr  'g' -> (dependent) q=8:39 in=A::D::f@8:7 def=2",
        "8:51-8:52  expr  'g' def=A::g@3:25",
        "8:51-8:52  expr  'g' def=A::g@4:25",
        "8:51-8:52  expr  'g' -> A<int>::g<Info>@4:25 found=A<int>::g@4:25 spec=A<int>::D::f@8:7",
        "8:51-8:52  expr  'g' -> A<long>::g<Info>@4:25 found=A<long>::g@4:25 spec=A<long>::D::f@8:7",
        "8:85-8:86  expr  'g' -> (dependent) q=8:70 in=A::D::f@8:7 def=2",
        "8:85-8:86  expr  'g' def=A::g@3:25",
        "8:85-8:86  expr  'g' def=A::g@4:25",
        "8:85-8:86  expr  'g' -> A<int>::g<Info>@4:25 found=A<int>::g@4:25 spec=A<int>::D::f@8:7",
        "8:85-8:86  expr  'g' -> A<long>::g<Info>@4:25 found=A<long>::g@4:25 spec=A<long>::D::f@8:7",
        "9:27-9:28  expr  'g' -> (dependent) in=A::D::fc@9:7 def=2",
        "9:27-9:28  expr  'g' def=A::g@3:25",
        "9:27-9:28  expr  'g' def=A::g@4:25",
        "9:27-9:28  expr  'g' -> A<int>::g<Info>@3:25 found=A<int>::g@3:25 spec=A<int>::D::fc@9:7 routes=none",
        "9:27-9:28  expr  'g' -> A<long>::g<Info>@3:25 found=A<long>::g@3:25 spec=A<long>::D::fc@9:7 routes=none",
    ];
    let (nk, wk) = dump_both_modes("wp5504-ci-base", "-std=c++17", src);
    for (mode, dump) in [("no-keys", &nk), ("with-keys", &wk)] {
        assert_no_spec_miss(dump, &format!("ci-base ({mode})"));
        assert_exact_named_rows(dump, &["g"], expected, &format!("ci-base ({mode})"));
    }
}

#[test]
fn cv_and_ref_qualifier_overloads_implicit_this() {
    let src = "\
struct A { int v; }; struct B2 { long w; };
struct Pass {
  template <class T> A &g() const;
  template <class T> B2 &g();
  template <class T> A &h() const &;
  template <class T> B2 &h() &&;
};
template <bool B> struct C : Pass {
  int fc() const { return g<int>().v; }
  long fn() { return g<int>().w; }
  int hc() const & { return h<int>().v; }
  long hr() && { return static_cast<C&&>(*this).template h<int>().w; }
};
int use() {
  C<false> c; const C<false> &cc = c;
  C<true> c2; const C<true> &cc2 = c2;
  return cc.fc() + c.fn() + cc.hc() + static_cast<C<false>&&>(c).hr()
       + cc2.fc() + c2.fn() + cc2.hc() + static_cast<C<true>&&>(c2).hr();
}
";
    let expected = &[
        "9:27-9:28  expr  'g' -> (dependent) in=C::fc@9:7 def=2",
        "9:27-9:28  expr  'g' def=Pass::g@3:25",
        "9:27-9:28  expr  'g' def=Pass::g@4:26",
        "9:27-9:28  expr  'g' -> Pass::g<int>@3:25 found=Pass::g@3:25 spec=C<false>::fc@9:7 routes=none",
        "9:27-9:28  expr  'g' -> Pass::g<int>@3:25 found=Pass::g@3:25 spec=C<true>::fc@9:7 routes=none",
        "10:22-10:23  expr  'g' -> (dependent) in=C::fn@10:8 def=2",
        "10:22-10:23  expr  'g' def=Pass::g@3:25",
        "10:22-10:23  expr  'g' def=Pass::g@4:26",
        "10:22-10:23  expr  'g' -> Pass::g<int>@4:26 found=Pass::g@4:26 spec=C<false>::fn@10:8 routes=none",
        "10:22-10:23  expr  'g' -> Pass::g<int>@4:26 found=Pass::g@4:26 spec=C<true>::fn@10:8 routes=none",
        "11:29-11:30  expr  'h' -> (dependent) in=C::hc@11:7 def=2",
        "11:29-11:30  expr  'h' def=Pass::h@5:25",
        "11:29-11:30  expr  'h' def=Pass::h@6:26",
        "11:29-11:30  expr  'h' -> Pass::h<int>@5:25 found=Pass::h@5:25 spec=C<false>::hc@11:7 routes=none",
        "11:29-11:30  expr  'h' -> Pass::h<int>@5:25 found=Pass::h@5:25 spec=C<true>::hc@11:7 routes=none",
        "12:58-12:59  template  'h' -> (dependent) in=C::hr@12:8 def=2",
        "12:58-12:59  template  'h' def=Pass::h@5:25",
        "12:58-12:59  template  'h' def=Pass::h@6:26",
        "12:58-12:59  template  'h' -> Pass::h<int>@6:26 found=Pass::h@6:26 spec=C<false>::hr@12:8 naming=C<false>@8:26",
        "12:58-12:59  template  'h' -> Pass::h<int>@6:26 found=Pass::h@6:26 spec=C<true>::hr@12:8 naming=C<true>@8:26",
    ];
    let (nk, wk) = dump_both_modes("wp5504-cv-ref", "-std=c++17", src);
    for (mode, dump) in [("no-keys", &nk), ("with-keys", &wk)] {
        assert_no_spec_miss(dump, &format!("cv-ref ({mode})"));
        assert_exact_named_rows(dump, &["g", "h"], expected, &format!("cv-ref ({mode})"));
    }
}

#[test]
fn expression_contexts_lambda_dmi_default_arg_decltype_noexcept_requires() {
    let src = "\
struct Info { int get(int f); };
struct Pass {
  template <class T> T &getAnalysis() const;
};
struct FunctionPass : Pass {};
template <bool B> struct Contexts : FunctionPass {
  int dmi = getAnalysis<Info>().get(1);
  int in_lambda(int f) {
    return [this, f]() { return getAnalysis<Info>().get(f) + this->getAnalysis<Info>().get(f); }();
  }
  int with_def(int x = static_cast<int>(sizeof(decltype(static_cast<Contexts *>(nullptr)->getAnalysis<Info>().get(0))))) {
    return x;
  }
  auto in_decltype(int f) -> decltype(getAnalysis<Info>().get(f)) {
    return getAnalysis<Info>().get(f);
  }
  int in_noexcept(int f) noexcept(noexcept(getAnalysis<Info>().get(f))) {
    return getAnalysis<Info>().get(f);
  }
  int in_requires(int f) {
    constexpr bool ok = requires { this->getAnalysis<Info>().get(f); getAnalysis<Info>().get(f); };
    return ok ? 1 : 0;
  }
};
int use(int f) {
  Contexts<false> c;
  return c.dmi + c.in_lambda(f) + c.with_def()
       + c.in_decltype(f) + c.in_noexcept(f) + c.in_requires(f);
}
";
    let expected = &[
        "14:39-14:50  expr  'getAnalysis' -> (dependent) in=Contexts::in_decltype@14:8 def=1",
        "14:39-14:50  expr  'getAnalysis' def=Pass::getAnalysis@3:25",
        "14:39-14:50  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Contexts<false>@6:26 routes=none",
        "11:91-11:102  member  'getAnalysis' -> (dependent) in=x@11:20 def=1",
        "11:91-11:102  member  'getAnalysis' def=Pass::getAnalysis@3:25",
        "11:91-11:102  member  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Contexts<false>::with_def@11:7 naming=Contexts<false>@6:26",
        "17:44-17:55  expr  'getAnalysis' -> (dependent) in=Contexts::in_noexcept@17:7 def=1",
        "17:44-17:55  expr  'getAnalysis' def=Pass::getAnalysis@3:25",
        "17:44-17:55  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Contexts<false>::in_noexcept@17:7 routes=none",
        "7:13-7:24  expr  'getAnalysis' -> (dependent) in=Contexts::dmi@7:7 def=1",
        "7:13-7:24  expr  'getAnalysis' def=Pass::getAnalysis@3:25",
        "7:13-7:24  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Contexts<false>::dmi@7:7 routes=none",
        "9:33-9:44  expr  'getAnalysis' -> (dependent) in=Contexts::in_lambda(int)::(lambda)::operator()@9:12 def=1",
        "9:33-9:44  expr  'getAnalysis' def=Pass::getAnalysis@3:25",
        "9:33-9:44  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Contexts<false>::in_lambda@8:7 routes=none",
        "9:68-9:79  member  'getAnalysis' -> (dependent) in=Contexts::in_lambda(int)::(lambda)::operator()@9:12 def=1",
        "9:68-9:79  member  'getAnalysis' def=Pass::getAnalysis@3:25",
        "9:68-9:79  member  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Contexts<false>::in_lambda@8:7 naming=Contexts<false>@6:26",
        "15:12-15:23  expr  'getAnalysis' -> (dependent) in=Contexts::in_decltype@14:8 def=1",
        "15:12-15:23  expr  'getAnalysis' def=Pass::getAnalysis@3:25",
        "15:12-15:23  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Contexts<false>::in_decltype@14:8 routes=none",
        "18:12-18:23  expr  'getAnalysis' -> (dependent) in=Contexts::in_noexcept@17:7 def=1",
        "18:12-18:23  expr  'getAnalysis' def=Pass::getAnalysis@3:25",
        "18:12-18:23  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Contexts<false>::in_noexcept@17:7 routes=none",
        "21:42-21:53  member  'getAnalysis' -> (dependent) in=Contexts::ok@21:20 def=1",
        "21:42-21:53  member  'getAnalysis' def=Pass::getAnalysis@3:25",
        "21:42-21:53  member  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Contexts<false>::in_requires@20:7 naming=Contexts<false>@6:26",
        "21:70-21:81  expr  'getAnalysis' -> (dependent) in=Contexts::ok@21:20 def=1",
        "21:70-21:81  expr  'getAnalysis' def=Pass::getAnalysis@3:25",
        "21:70-21:81  expr  'getAnalysis' -> Pass::getAnalysis<Info>@3:25 found=Pass::getAnalysis@3:25 spec=Contexts<false>::in_requires@20:7 routes=none",
    ];
    let (nk, wk) = dump_both_modes("wp5492-contexts", "-std=c++20", src);
    for (mode, dump) in [("no-keys", &nk), ("with-keys", &wk)] {
        assert_no_spec_miss(dump, &format!("contexts ({mode})"));
        assert_exact_named_rows(dump, &["getAnalysis"], expected, &format!("contexts ({mode})"));
    }
}

const ROUND_TRIP_HDR: &str = "\
struct Info { int get(int f); };
struct Pass {
  template <class T> T &getAnalysis() const;
  Info &plain() const;
  template <class T> static T &sget();
};
struct FunctionPass : Pass {};
template <bool B> struct Common : FunctionPass {
  int a(int f) { auto &r = getAnalysis<Info>(); return r.get(f); }
  int b(int f) { return getAnalysis<Info>().get(f); }
  int c(int f) { return this->getAnalysis<Info>().get(f); }
  int d(int f) { return B ? getAnalysis<Info>().get(f) : 0; }
  int q1(int f) { return Pass::getAnalysis<Info>().get(f); }
  int q2(int f) { return FunctionPass::getAnalysis<Info>().get(f); }
  int c1(int f) { return plain().get(f); }
  int c3(int f) { return sget<Info>().get(f); }
};
";

const ROUND_TRIP_MAIN: &str = "\
int use(int f) {
  Common<false> x; Common<true> y;
  return x.a(f) + x.b(f) + x.c(f) + x.d(f) + x.q1(f) + x.q2(f) + x.c1(f) + x.c3(f)
       + y.a(f) + y.b(f) + y.c(f) + y.d(f);
}
";

#[test]
fn pch_snapshot_round_trip() {
    for keys in [false, true] {
        let dir = scratch(if keys { "wp5492-pch-keys" } else { "wp5492-pch" });
        std::fs::write(dir.join("h.h"), ROUND_TRIP_HDR).unwrap();
        std::fs::write(dir.join("m.cpp"), ROUND_TRIP_MAIN).unwrap();
        let flag = if keys { "-fkiln-written-ref-keys" } else { "-fkiln-written-refs" };

        let plain = run_kiln(
            &dir,
            &[
                "-std=c++20",
                "-fsyntax-only",
                flag,
                "-fkiln-dump-written-refs",
                "-include",
                "h.h",
                "m.cpp",
            ],
        );
        assert_eq!(plain.code, 0, "{}", plain.stderr);
        assert_no_spec_miss(&plain.stdout, "pch plain");

        let made = run_kiln(&dir, &["-std=c++20", flag, "-x", "c++-header", "h.h", "-o", "h.pch"]);
        assert_eq!(made.code, 0, "{}", made.stderr);

        let via_pch = run_kiln(
            &dir,
            &[
                "-std=c++20",
                "-fsyntax-only",
                flag,
                "-fkiln-dump-written-refs",
                "-include-pch",
                "h.pch",
                "m.cpp",
            ],
        );
        assert_eq!(via_pch.code, 0, "{}", via_pch.stderr);
        assert!(via_pch.stderr.contains("snapshot-timing: restore"), "{}", via_pch.stderr);
        assert_eq!(via_pch.stdout, plain.stdout, "PCH dump differs from -include (keys={keys})");
    }
}

const MODULE_SRC: &str = "\
export module implicit_this_tid;
export struct Info { int get(int f); };
export struct Pass {
  template <class T> T &getAnalysis() const;
  Info &plain() const;
};
export struct FunctionPass : Pass {};
export template <bool B> struct Common : FunctionPass {
  int a(int f) { auto &r = getAnalysis<Info>(); return r.get(f); }
  int b(int f) { return getAnalysis<Info>().get(f); }
  int c(int f) { return this->getAnalysis<Info>().get(f); }
  int d(int f) { return B ? getAnalysis<Info>().get(f) : 0; }
  int q1(int f) { return Pass::getAnalysis<Info>().get(f); }
  int q2(int f) { return FunctionPass::getAnalysis<Info>().get(f); }
  int c1(int f) { return plain().get(f); }
};
";

const MODULE_EXACT_ROWS: &[&str] = &[
    "implicit_this_tid.cppm:9:28-9:39  expr  'getAnalysis' -> (dependent) in=Common::r@implicit_this_tid.cppm:9:24 def=1",
    "implicit_this_tid.cppm:9:28-9:39  expr  'getAnalysis' def=Pass::getAnalysis@implicit_this_tid.cppm:4:25",
    "implicit_this_tid.cppm:9:28-9:39  expr  'getAnalysis' -> Pass::getAnalysis<Info>@implicit_this_tid.cppm:4:25 found=Pass::getAnalysis@implicit_this_tid.cppm:4:25 spec=Common<false>::a@implicit_this_tid.cppm:9:7 routes=none",
    "implicit_this_tid.cppm:9:28-9:39  expr  'getAnalysis' -> Pass::getAnalysis<Info>@implicit_this_tid.cppm:4:25 found=Pass::getAnalysis@implicit_this_tid.cppm:4:25 spec=Common<true>::a@implicit_this_tid.cppm:9:7 routes=none",
    "implicit_this_tid.cppm:10:25-10:36  expr  'getAnalysis' -> (dependent) in=Common::b@implicit_this_tid.cppm:10:7 def=1",
    "implicit_this_tid.cppm:10:25-10:36  expr  'getAnalysis' def=Pass::getAnalysis@implicit_this_tid.cppm:4:25",
    "implicit_this_tid.cppm:10:25-10:36  expr  'getAnalysis' -> Pass::getAnalysis<Info>@implicit_this_tid.cppm:4:25 found=Pass::getAnalysis@implicit_this_tid.cppm:4:25 spec=Common<false>::b@implicit_this_tid.cppm:10:7 routes=none",
    "implicit_this_tid.cppm:10:25-10:36  expr  'getAnalysis' -> Pass::getAnalysis<Info>@implicit_this_tid.cppm:4:25 found=Pass::getAnalysis@implicit_this_tid.cppm:4:25 spec=Common<true>::b@implicit_this_tid.cppm:10:7 routes=none",
    "implicit_this_tid.cppm:11:31-11:42  member  'getAnalysis' -> (dependent) in=Common::c@implicit_this_tid.cppm:11:7 def=1",
    "implicit_this_tid.cppm:11:31-11:42  member  'getAnalysis' def=Pass::getAnalysis@implicit_this_tid.cppm:4:25",
    "implicit_this_tid.cppm:11:31-11:42  member  'getAnalysis' -> Pass::getAnalysis<Info>@implicit_this_tid.cppm:4:25 found=Pass::getAnalysis@implicit_this_tid.cppm:4:25 spec=Common<false>::c@implicit_this_tid.cppm:11:7 naming=Common<false>@implicit_this_tid.cppm:8:33",
    "implicit_this_tid.cppm:11:31-11:42  member  'getAnalysis' -> Pass::getAnalysis<Info>@implicit_this_tid.cppm:4:25 found=Pass::getAnalysis@implicit_this_tid.cppm:4:25 spec=Common<true>::c@implicit_this_tid.cppm:11:7 naming=Common<true>@implicit_this_tid.cppm:8:33",
    "implicit_this_tid.cppm:12:29-12:40  expr  'getAnalysis' -> (dependent) in=Common::d@implicit_this_tid.cppm:12:7 def=1",
    "implicit_this_tid.cppm:12:29-12:40  expr  'getAnalysis' def=Pass::getAnalysis@implicit_this_tid.cppm:4:25",
    "implicit_this_tid.cppm:12:29-12:40  expr  'getAnalysis' -> Pass::getAnalysis<Info>@implicit_this_tid.cppm:4:25 found=Pass::getAnalysis@implicit_this_tid.cppm:4:25 spec=Common<false>::d@implicit_this_tid.cppm:12:7 routes=none",
    "implicit_this_tid.cppm:12:29-12:40  expr  'getAnalysis' -> Pass::getAnalysis<Info>@implicit_this_tid.cppm:4:25 found=Pass::getAnalysis@implicit_this_tid.cppm:4:25 spec=Common<true>::d@implicit_this_tid.cppm:12:7 routes=none",
    "implicit_this_tid.cppm:13:32-13:43  expr  'getAnalysis' -> (dependent) q=implicit_this_tid.cppm:13:26 in=Common::q1@implicit_this_tid.cppm:13:7 def=1",
    "implicit_this_tid.cppm:13:32-13:43  expr  'getAnalysis' def=Pass::getAnalysis@implicit_this_tid.cppm:4:25",
    "implicit_this_tid.cppm:13:32-13:43  expr  'getAnalysis' -> Pass::getAnalysis<Info>@implicit_this_tid.cppm:4:25 found=Pass::getAnalysis@implicit_this_tid.cppm:4:25 spec=Common<false>::q1@implicit_this_tid.cppm:13:7",
    "implicit_this_tid.cppm:14:40-14:51  expr  'getAnalysis' -> (dependent) q=implicit_this_tid.cppm:14:26 in=Common::q2@implicit_this_tid.cppm:14:7 def=1",
    "implicit_this_tid.cppm:14:40-14:51  expr  'getAnalysis' def=Pass::getAnalysis@implicit_this_tid.cppm:4:25",
    "implicit_this_tid.cppm:14:40-14:51  expr  'getAnalysis' -> Pass::getAnalysis<Info>@implicit_this_tid.cppm:4:25 found=Pass::getAnalysis@implicit_this_tid.cppm:4:25 spec=Common<false>::q2@implicit_this_tid.cppm:14:7 naming=FunctionPass@implicit_this_tid.cppm:7:15",
    "implicit_this_tid.cppm:15:26-15:31  expr  'plain' -> Pass::plain@implicit_this_tid.cppm:5:9 in=Common::c1@implicit_this_tid.cppm:15:7 would-be-dep routes=none",
];

#[test]
fn module_image_round_trip() {
    let imp_src = "\
import implicit_this_tid;
int use(int f) {
  Common<false> x; Common<true> y;
  return x.a(f) + x.b(f) + x.c(f) + x.d(f) + x.q1(f) + x.q2(f) + x.c1(f)
       + y.a(f) + y.b(f) + y.c(f) + y.d(f);
}
";
    for keys in [false, true] {
        let dir = scratch(if keys { "wp5492-mod-keys" } else { "wp5492-mod" });
        std::fs::write(dir.join("implicit_this_tid.cppm"), MODULE_SRC).unwrap();
        std::fs::write(dir.join("imp.cpp"), imp_src).unwrap();
        let flag = if keys { "-fkiln-written-ref-keys" } else { "-fkiln-written-refs" };

        let made = run_kiln(
            &dir,
            &[
                "-std=c++20",
                "-fkiln-bmi-image",
                "--precompile",
                flag,
                "-x",
                "c++-module",
                "implicit_this_tid.cppm",
                "-o",
                "implicit_this_tid.pcm",
            ],
        );
        assert_eq!(made.code, 0, "{}", made.stderr);

        let via_img = run_kiln(
            &dir,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-v",
                "-fkiln-bmi-image",
                flag,
                "-fkiln-dump-written-refs",
                "-fmodule-file=implicit_this_tid=implicit_this_tid.pcm",
                "imp.cpp",
            ],
        );
        assert_eq!(via_img.code, 0, "{}", via_img.stderr);
        assert!(
            via_img.stderr.contains("imported 'implicit_this_tid' from its declaration image"),
            "{}",
            via_img.stderr
        );
        assert_no_spec_miss(&via_img.stdout, &format!("module image (keys={keys})"));
        assert_exact_named_rows(
            &via_img.stdout,
            &["getAnalysis", "plain"],
            MODULE_EXACT_ROWS,
            &format!("module image (keys={keys})"),
        );
    }
}

#[test]
fn diagnostics_late_declared() {
    // 1a. Member template declared in a dependent base defined after the class template.
    let late_base = "\
struct Info { int get(int f); };
template <class T> struct Base;
template <class T> struct Derived : Base<T> {
  int f(int x) { return this->template getAnalysis<Info>().get(x); }
};
template <class T> struct Base {
  template <class U> U &getAnalysis() const;
};
int use(int x) { Derived<int> d; return d.f(x); }
";
    let (nk, wk) = dump_both_modes("wp5492-late-base", "-std=c++17", late_base);
    for (mode, dump) in [("no-keys", &nk), ("with-keys", &wk)] {
        assert_no_spec_miss(dump, &format!("late-base ({mode})"));
        assert_exact_named_rows(
            dump,
            &["getAnalysis"],
            &[
                "4:40-4:51  template  'getAnalysis' -> (dependent) in=Derived::f@4:7",
                "4:40-4:51  template  'getAnalysis' -> Base<int>::getAnalysis<Info>@7:25 found=Base<int>::getAnalysis@7:25 spec=Derived<int>::f@4:7 naming=Derived<int>@3:27",
            ],
            &format!("late-base ({mode})"),
        );
    }

    // 1b. Member template declared in the class template after the method body.
    let late_member = "\
struct Info { int get(int f); };
struct Pass { template <class T> T &getAnalysis() const; };
struct FunctionPass : Pass {};
template <bool B> struct Common : FunctionPass {
  int f(int x) { return later<Info>().get(x); }
  template <class T> T &later() const;
};
int use(int x) { Common<false> c; return c.f(x); }
";
    let (nk, wk) = dump_both_modes("wp5492-late-member", "-std=c++17", late_member);
    for (mode, dump) in [("no-keys", &nk), ("with-keys", &wk)] {
        assert_no_spec_miss(dump, &format!("late-member ({mode})"));
        assert_exact_named_rows(
            dump,
            &["later"],
            &[
                "5:25-5:30  expr  'later' -> (dependent) in=Common::f@5:7 def=1",
                "5:25-5:30  expr  'later' def=Common::later@6:25",
                "5:25-5:30  expr  'later' -> Common<false>::later<Info>@6:25 found=Common<false>::later@6:25 spec=Common<false>::f@5:7 routes=none",
            ],
            &format!("late-member ({mode})"),
        );
    }
}

#[test]
fn diagnostics_derived_hiding() {
    // 2a. Derived class hides base member template with a non-template member.
    let hide_err = "\
struct Info { int get(int f); };
struct Pass { template <class T> T &getAnalysis() const; };
struct FunctionPass : Pass {};
template <bool B> struct Common : FunctionPass {
  int getAnalysis;
  int f(int x) { return getAnalysis<Info>().get(x); }
};
int use(int x) { Common<false> c; return c.f(x); }
";
    let dir = scratch("wp5492-hide-err");
    std::fs::write(dir.join("d.cpp"), hide_err).unwrap();
    let out = run_kiln(&dir, &["-std=c++17", "-fsyntax-only", "d.cpp"]);
    assert_ne!(out.code, 0, "hiding non-template must fail");
    let errs: Vec<&str> = out.stderr.lines().filter(|l| l.contains(": error:")).collect();
    assert_eq!(
        errs,
        vec![
            "d.cpp:6:25: error: 'getAnalysis' does not name a template but is followed by template arguments"
        ],
        "unexpected hiding error:\n{}",
        out.stderr
    );

    // 2b. Derived class hides base member template with its own member template.
    let hide_tmpl = "\
struct Info { int get(int f); };
struct Pass { template <class T> T &getAnalysis() const; };
struct FunctionPass : Pass {};
template <bool B> struct Common : FunctionPass {
  template <class T> T &getAnalysis() const;
  int f(int x) { return getAnalysis<Info>().get(x) + Pass::getAnalysis<Info>().get(x); }
};
int use(int x) { Common<false> c; return c.f(x); }
";
    let (nk, wk) = dump_both_modes("wp5492-hide-tmpl", "-std=c++17", hide_tmpl);
    for (mode, dump) in [("no-keys", &nk), ("with-keys", &wk)] {
        assert_no_spec_miss(dump, &format!("hide-tmpl ({mode})"));
        assert_exact_named_rows(
            dump,
            &["getAnalysis"],
            &[
                "6:25-6:36  expr  'getAnalysis' -> (dependent) in=Common::f@6:7 def=1",
                "6:25-6:36  expr  'getAnalysis' def=Common::getAnalysis@5:25",
                "6:25-6:36  expr  'getAnalysis' -> Common<false>::getAnalysis<Info>@5:25 found=Common<false>::getAnalysis@5:25 spec=Common<false>::f@6:7 routes=none",
                "6:60-6:71  expr  'getAnalysis' -> (dependent) q=6:54 in=Common::f@6:7 def=1",
                "6:60-6:71  expr  'getAnalysis' def=Pass::getAnalysis@2:37",
                "6:60-6:71  expr  'getAnalysis' -> Pass::getAnalysis<Info>@2:37 found=Pass::getAnalysis@2:37 spec=Common<false>::f@6:7",
            ],
            &format!("hide-tmpl ({mode})"),
        );
    }
}

#[test]
fn diagnostics_inaccessible_base_member() {
    // 3. Inaccessible base member: uninstantiated compiles cleanly; instantiated
    // diagnoses private access per specialization (befriended specialization succeeds).
    let inacc_base = "\
struct Info { int get(int f); };
template <bool B> struct Common;
class Pass {
  template <class T> T &getAnalysis() const;
  friend struct Common<false>;
};
struct FunctionPass : Pass {};
template <bool B> struct Common : FunctionPass {
  int f(int x) { return getAnalysis<Info>().get(x); }
};
";
    let dir_uninst = scratch("wp5492-inacc-uninst");
    std::fs::write(dir_uninst.join("d.cpp"), inacc_base).unwrap();
    let ok = run_kiln(&dir_uninst, &["-std=c++17", "-fsyntax-only", "d.cpp"]);
    assert_eq!(ok.code, 0, "uninstantiated inaccessible must compile cleanly:\n{}", ok.stderr);

    let dir_friend = scratch("wp5492-inacc-friend");
    std::fs::write(
        dir_friend.join("d.cpp"),
        format!("{inacc_base}int use(int x) {{ Common<false> a; return a.f(x); }}\n"),
    )
    .unwrap();
    let ok = run_kiln(&dir_friend, &["-std=c++17", "-fsyntax-only", "d.cpp"]);
    assert_eq!(ok.code, 0, "befriended Common<false> must compile cleanly:\n{}", ok.stderr);

    let dir_bad = scratch("wp5492-inacc-bad");
    std::fs::write(
        dir_bad.join("d.cpp"),
        format!("{inacc_base}int use(int x) {{ Common<true> b; return b.f(x); }}\n"),
    )
    .unwrap();
    let bad = run_kiln(&dir_bad, &["-std=c++17", "-fsyntax-only", "d.cpp"]);
    assert_ne!(bad.code, 0, "unbefriended Common<true> must fail");
    let errs: Vec<&str> = bad.stderr.lines().filter(|l| l.contains(": error:")).collect();
    assert_eq!(
        errs,
        vec!["d.cpp:9:25: error: 'getAnalysis' is a private member of 'Pass'"],
        "unexpected inaccessible error:\n{}",
        bad.stderr
    );
    assert!(
        bad.stderr.contains(
            "d.cpp:11:43: note: in instantiation of member function 'Common<true>::f' requested here"
        ),
        "missing instantiation note:\n{}",
        bad.stderr
    );
}

#[test]
fn diagnostics_deleted_and_explicit_specialization() {
    // 4. Deleted base member: uninstantiated compiles cleanly; instantiated diagnoses deletion.
    let del_base = "\
struct Info { int get(int f); };
struct Pass { template <class T> T &getAnalysis() const = delete; };
struct FunctionPass : Pass {};
template <bool B> struct Common : FunctionPass {
  int f(int x) { return getAnalysis<Info>().get(x); }
};
";
    let dir_del_uninst = scratch("wp5492-del-uninst");
    std::fs::write(dir_del_uninst.join("d.cpp"), del_base).unwrap();
    let ok = run_kiln(&dir_del_uninst, &["-std=c++17", "-fsyntax-only", "d.cpp"]);
    assert_eq!(ok.code, 0, "uninstantiated deleted must compile cleanly:\n{}", ok.stderr);

    let dir_del_inst = scratch("wp5492-del-inst");
    std::fs::write(
        dir_del_inst.join("d.cpp"),
        format!("{del_base}int use(int x) {{ Common<false> c; return c.f(x); }}\n"),
    )
    .unwrap();
    let bad = run_kiln(&dir_del_inst, &["-std=c++17", "-fsyntax-only", "d.cpp"]);
    assert_ne!(bad.code, 0, "instantiated deleted must fail");
    let errs: Vec<&str> = bad.stderr.lines().filter(|l| l.contains(": error:")).collect();
    assert_eq!(
        errs,
        vec!["d.cpp:5:25: error: call to deleted member function 'getAnalysis'"],
        "unexpected deleted error:\n{}",
        bad.stderr
    );
    assert!(
        bad.stderr.contains(
            "d.cpp:7:44: note: in instantiation of member function 'Common<false>::f' requested here"
        ),
        "missing instantiation note:\n{}",
        bad.stderr
    );

    // 5. Explicit specialization removing the base: Common<true> compiles cleanly
    // while Common<false> instantiates the primary template.
    let expl_spec = "\
struct Info { int get(int f); };
struct Pass { template <class T> T &getAnalysis() const; };
struct FunctionPass : Pass {};
template <bool B> struct Common : FunctionPass {
  int f(int x) { return getAnalysis<Info>().get(x); }
};
template <> struct Common<true> {
  int f(int x) { return x; }
};
int use(int x) { Common<false> a; Common<true> b; return a.f(x) + b.f(x); }
";
    let (nk, wk) = dump_both_modes("wp5492-expl-spec", "-std=c++17", expl_spec);
    for (mode, dump) in [("no-keys", &nk), ("with-keys", &wk)] {
        assert_no_spec_miss(dump, &format!("expl-spec ({mode})"));
        assert_exact_named_rows(
            dump,
            &["getAnalysis"],
            &[
                "5:25-5:36  expr  'getAnalysis' -> (dependent) in=Common::f@5:7 def=1",
                "5:25-5:36  expr  'getAnalysis' def=Pass::getAnalysis@2:37",
                "5:25-5:36  expr  'getAnalysis' -> Pass::getAnalysis<Info>@2:37 found=Pass::getAnalysis@2:37 spec=Common<false>::f@5:7 routes=none",
            ],
            &format!("expl-spec ({mode})"),
        );
    }
}
