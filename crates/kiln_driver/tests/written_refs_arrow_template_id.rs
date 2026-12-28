//! WP-5475: member template-ids with dependent explicit arguments accessed
//! through an overloaded `operator->` on a non-type-dependent class object
//! inside a template ([over.ref]/1, [temp.res.general]/6; spec/ast.md §18.9.4,
//! §18.13.6; spec/diag.md §7.4). Reduced from real code.
//!
//! Covers:
//! - the three reduced cases (`r1`, `r2` with `->template`, `r3` with a pack
//!   in explicit arguments),
//! - chained `operator->` (chains of 2 and 3, with temporaries and
//!   ref-qualified links),
//! - class-template member functions (`this->m->get<T>()`), static member
//!   templates, lambdas, member variable templates (`s->v<T>` and by-address
//!   NTTP `s->vp<&k>`), qualified `s->Base::bget<T>()`, conversion-to-pointer
//!   plus `operator->`, dependent call arguments, non-called operands and
//!   `decltype(...)`, `const`/ref-qualified overloads, inherited and
//!   `using`-declared `operator->`, uninstantiated patterns, multiple
//!   instantiations, `requires`-expressions, default arguments, and SFINAE,
//! - exact full-set assertions of all `'->'` operator rows and all `member` /
//!   `template` rows across every test in both keys-off and keys-on modes,
//! - all four no-miss controls plus the dependent-type member control
//!   (`Ptr<Inner<T>>`),
//! - PCH snapshot and C++20 module-image round-trips, both with and without
//!   `-fkiln-written-ref-keys`,
//! - definition-time and per-instantiation diagnostics for ill-formed and
//!   inaccessible `operator->` targets (including friend specialization access),
//! - the known gap of a member splice after `operator->` (WP-5614).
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

fn assert_clean_dump(dump: &str, ctx: &str) {
    for line in dump.lines() {
        assert!(!line.starts_with("spec-miss "), "{ctx}: unexpected spec-miss: {line}\n{dump}");
        assert!(
            !(line.contains("operator  '->'") && line.contains("(unresolved)")),
            "{ctx}: unexpected unresolved arrow operator: {line}\n{dump}"
        );
    }
}

/// Exact full-set comparison of EVERY `operator  '->'`, `member  '`, and
/// `template  '` row in `dump`. Rules out missing pattern/`def=`/`spec=` rows
/// and any stray per-specialization, `(dependent)`, or `(unresolved)` `'->'`
/// row anywhere in the translation unit.
fn assert_exact_arrow_and_member_rows(dump: &str, expected: &[&str], ctx: &str) {
    let actual: Vec<&str> = dump
        .lines()
        .filter(|line| {
            line.contains("  operator  '->'")
                || line.contains("  member  '")
                || line.contains("  template  '")
        })
        .collect();
    assert_eq!(
        actual, expected,
        "{ctx}: exact arrow/member/template row set mismatch\n--- full dump ---\n{dump}"
    );
}

#[test]
fn reduced_repros_r1_r2_r3() {
    let r1 = "\
struct State {
  template <class T> int get() const { return 0; }
};
struct Ref { State *p; State *operator->() const { return p; } };
template <class T> int has(Ref s) { return s->get<T>(); }
int helper() { return 0; }
int use(Ref s) { return helper() + has<int>(s); }
";
    let r1_rows = &[
        "5:47-5:50  member  'get' -> (dependent) in=has@5:24 def=1",
        "5:47-5:50  member  'get' def=State::get@2:26",
        "5:47-5:50  member  'get' -> State::get<int>@2:26 found=State::get@2:26 spec=has<int>@5:24",
        "5:45-5:47  operator  '->' -> Ref::operator->@4:31 in=has@5:24 how=member routes=none search=operator->:member",
    ];
    let (nk, wk) = dump_both_modes("wp5475-r1", "-std=c++17", r1);
    for (mode, dump) in [("no-keys", &nk), ("with-keys", &wk)] {
        assert_clean_dump(dump, &format!("r1 ({mode})"));
        assert_exact_arrow_and_member_rows(dump, r1_rows, &format!("r1 ({mode})"));
    }

    let r2 = "\
template <class T> struct Ptr { T *p; T *operator->() const { return p; } };
struct Base { template <class E> bool isA() const { return false; } };
template <class T> struct Expected {
  Ptr<Base> *storage;
  template <class E> bool errorIsA() const { return (*storage)->template isA<E>(); }
};
struct Pause {};
int helper() { return 0; }
int use(Expected<int> e) { return helper() + e.errorIsA<Pause>(); }
";
    let r2_rows = &[
        "4:3-4:6  template  'Ptr' -> Ptr@1:27 in=Expected::storage@4:14 routes=ord(::->Ptr@1:27)",
        "5:74-5:77  template  'isA' -> (dependent) in=Expected::errorIsA@5:27 def=1",
        "5:74-5:77  template  'isA' def=Base::isA@2:39",
        "5:74-5:77  template  'isA' -> Base::isA<Pause>@2:39 found=Base::isA@2:39 spec=Expected<int>::errorIsA<Pause>@5:27",
        "5:63-5:65  operator  '->' -> Ptr<Base>::operator->@1:42 in=Expected::errorIsA@5:27 how=member routes=none search=operator->:member",
        "9:9-9:17  template  'Expected' -> Expected@3:27 in=e@9:23 routes=ord(::->Expected@3:27)",
        "9:48-9:56  member  'errorIsA' -> Expected<int>::errorIsA<Pause>@5:27 found=Expected<int>::errorIsA@5:27 in=use@9:5",
    ];
    let (nk, wk) = dump_both_modes("wp5475-r2", "-std=c++17", r2);
    for (mode, dump) in [("no-keys", &nk), ("with-keys", &wk)] {
        assert_clean_dump(dump, &format!("r2 ({mode})"));
        assert_exact_arrow_and_member_rows(dump, r2_rows, &format!("r2 ({mode})"));
    }

    let r3 = "\
template <class T> struct Ptr { T *p; T *operator->() const { return p; } };
struct Control { template <class Sig, class... A> int call(A... a) { return sizeof...(A); } };
struct Session {
  Ptr<Control> epc;
  template <class Sig, class... A> int call(A... a) { return epc->call<Sig, A...>(a...); }
};
int helper() { return 0; }
int use(Session &s) { return helper() + s.call<void(int)>(1, 2); }
";
    let r3_rows = &[
        "4:3-4:6  template  'Ptr' -> Ptr@1:27 in=Session::epc@4:16 routes=ord(::->Ptr@1:27)",
        "5:67-5:71  member  'call' -> (dependent) in=Session::call@5:40 def=1",
        "5:67-5:71  member  'call' def=Control::call@2:55",
        "5:67-5:71  member  'call' -> Control::call<void (int), int, int>@2:55 found=Control::call@2:55 spec=Session::call<void (int), int, int>@5:40",
        "5:65-5:67  operator  '->' -> Ptr<Control>::operator->@1:42 in=Session::call@5:40 how=member routes=none search=operator->:member",
        "8:43-8:47  member  'call' -> Session::call<void (int), int, int>@5:40 found=Session::call@5:40 in=use@8:5",
    ];
    let (nk, wk) = dump_both_modes("wp5475-r3", "-std=c++17", r3);
    for (mode, dump) in [("no-keys", &nk), ("with-keys", &wk)] {
        assert_clean_dump(dump, &format!("r3 ({mode})"));
        assert_exact_arrow_and_member_rows(dump, r3_rows, &format!("r3 ({mode})"));
    }
}

const VARIANTS_SRC: &str = "\
struct Base {
  template <class T> int bget() const { return 1; }
};
struct State : Base {
  template <class T> int get() const { return 1; }
  template <class T> int get(T x) const { return (int)sizeof(x); }
  template <class T> static int sget() { return 2; }
  template <class T> static constexpr int v = 3;
  template <const int *P> static constexpr int vp = 4;
};
struct StateMut {
  template <class T> int get() { return 10; }
};
struct Ref { State *p; State *operator->() const { return p; } };
struct Ref2 { Ref r; Ref operator->() const { return r; } };
struct Link1 {
  State *p;
  ~Link1() {}
  State *operator->() && { return p; }
  State *operator->() const & = delete;
};
struct Link2 {
  State *p;
  ~Link2() {}
  Link1 operator->() && { return Link1{p}; }
  Link1 operator->() const & = delete;
};
struct Link3 {
  State *p;
  Link2 operator->() const { return Link2{p}; }
};
struct QualRef {
  State *cp;
  StateMut *mp;
  StateMut *operator->() & { return mp; }
  const State *operator->() const & { return cp; }
  State *operator->() && { return cp; }
};
struct ArrowBase {
  State *p;
  State *operator->() const { return p; }
};
struct InheritRef : ArrowBase {};
struct UsingRef : private ArrowBase {
  using ArrowBase::operator->;
  UsingRef(State *q) : ArrowBase{q} {}
};
struct ConvAndArrow {
  State *p;
  operator State *() const { return p; }
  State *operator->() const { return p; }
};

template <class T> int v_chain2(Ref2 s) { return s->get<T>(); }
template <class T> int v_chain3(Link3 s) { return s->get<T>(); }
template <class T> int v_static(Ref s) { return s->sget<T>(); }
template <class T> int v_var(Ref s) { return s->v<T>; }
template <class T> int v_qual_b(Ref s) { return s->Base::bget<T>(); }
template <class T> int v_lambda(Ref s) { return [s]() { return s->get<T>(); }(); }
template <class T> int v_decltype(Ref s) { using R = decltype(s->get<T>()); return (int)sizeof(R); }
template <class T> int v_dep_arg(Ref s, T x) { return s->get<T>(x); }
template <class T> int v_noncall(Ref s) {
  auto fp = s->sget<T>;
  using VP = decltype(&s->v<T>);
  return fp() + (int)sizeof(VP);
}
template <class T> int v_qual_ovl(QualRef &l, const QualRef &cl, QualRef &&r) {
  return l->get<T>() + cl->get<T>() + static_cast<QualRef &&>(r)->get<T>();
}
template <class T> int v_inherit(InheritRef s) { return s->get<T>(); }
template <class T> int v_using(UsingRef s) { return s->get<T>(); }
template <class T> int v_conv_arrow(ConvAndArrow s) { return s->get<T>(); }
template <class T> int v_defarg(Ref s, int x = Ref{nullptr}->get<T>()) { return s->get<T>() + x; }
template <class T> bool v_req(Ref s) { return requires { s->get<T>(); }; }
template <class T> int v_uninst(Ref s) { return s->get<T>(); }
template <class T> int v_two(Ref s) { return s->get<T>(); }
template <class T> struct W {
  static constexpr int k = 0;
  Ref m;
  int has() { return m->get<T>(); }
  int via_this() { return this->m->get<T>(); }
  int by_addr() { return m->vp<&k>; }
};

int use(State *sp, StateMut *mp) {
  Ref s{sp};
  Ref2 s2{s};
  Link3 l3{sp};
  QualRef qr{sp, mp};
  InheritRef ir{sp};
  UsingRef ur{sp};
  ConvAndArrow ca{sp};
  W<int> w{s};
  return v_chain2<int>(s2)
       + v_chain3<int>(l3)
       + v_static<int>(s)
       + v_var<int>(s)
       + v_qual_b<int>(s)
       + v_lambda<int>(s)
       + v_decltype<int>(s)
       + v_dep_arg<int>(s, 1)
       + v_noncall<int>(s)
       + v_qual_ovl<int>(qr, qr, QualRef{sp, mp})
       + v_inherit<int>(ir)
       + v_using<int>(ur)
       + v_conv_arrow<int>(ca)
       + v_defarg<int>(s)
       + (int)v_req<int>(s)
       + v_two<int>(s)
       + v_two<long>(s)
       + w.has()
       + w.via_this()
       + w.by_addr();
}
";

const VARIANTS_EXACT_ROWS: &[&str] = &[
    // v_chain2: full member rows + both operator-> links
    "54:53-54:56  member  'get' -> (dependent) in=v_chain2@54:24 def=2",
    "54:53-54:56  member  'get' def=State::get@5:26",
    "54:53-54:56  member  'get' def=State::get@6:26",
    "54:53-54:56  member  'get' -> State::get<int>@5:26 found=State::get@5:26 spec=v_chain2<int>@54:24",
    "54:51-54:53  operator  '->' -> Ref2::operator->@15:26 in=v_chain2@54:24 how=member routes=none search=operator->:member",
    "54:51-54:53  operator  '->' -> Ref::operator->@14:31 in=v_chain2@54:24 how=member routes=none search=operator->:member",
    // v_chain3: full member rows + all 3 operator-> links in application order
    "55:54-55:57  member  'get' -> (dependent) in=v_chain3@55:24 def=2",
    "55:54-55:57  member  'get' def=State::get@5:26",
    "55:54-55:57  member  'get' def=State::get@6:26",
    "55:54-55:57  member  'get' -> State::get<int>@5:26 found=State::get@5:26 spec=v_chain3<int>@55:24",
    "55:52-55:54  operator  '->' -> Link3::operator->@30:9 in=v_chain3@55:24 how=member routes=none search=operator->:member",
    "55:52-55:54  operator  '->' -> Link2::operator->@25:9 in=v_chain3@55:24 how=member routes=none search=operator->:member",
    "55:52-55:54  operator  '->' -> Link1::operator->@19:10 in=v_chain3@55:24 how=member routes=none search=operator->:member",
    // v_static
    "56:52-56:56  member  'sget' -> (dependent) in=v_static@56:24 def=1",
    "56:52-56:56  member  'sget' def=State::sget@7:33",
    "56:52-56:56  member  'sget' -> State::sget<int>@7:33 found=State::sget@7:33 spec=v_static<int>@56:24",
    "56:50-56:52  operator  '->' -> Ref::operator->@14:31 in=v_static@56:24 how=member routes=none search=operator->:member",
    // v_var
    "57:49-57:50  member  'v' -> State::v@8:43 in=v_var@57:24",
    "57:47-57:49  operator  '->' -> Ref::operator->@14:31 in=v_var@57:24 how=member routes=none search=operator->:member",
    // v_qual_b
    "58:58-58:62  member  'bget' -> (dependent) q=58:52 in=v_qual_b@58:24 def=1",
    "58:58-58:62  member  'bget' def=Base::bget@2:26",
    "58:58-58:62  member  'bget' -> Base::bget<int>@2:26 found=Base::bget@2:26 spec=v_qual_b<int>@58:24",
    "58:50-58:52  operator  '->' -> Ref::operator->@14:31 in=v_qual_b@58:24 how=member routes=none search=operator->:member",
    // v_lambda
    "59:67-59:70  member  'get' -> (dependent) in=v_lambda(Ref)::(lambda)::operator()@59:49 def=2",
    "59:67-59:70  member  'get' def=State::get@5:26",
    "59:67-59:70  member  'get' def=State::get@6:26",
    "59:67-59:70  member  'get' -> State::get<int>@5:26 found=State::get@5:26 spec=v_lambda<int>@59:24",
    "59:65-59:67  operator  '->' -> Ref::operator->@14:31 in=v_lambda(Ref)::(lambda)::operator()@59:49 how=member routes=none search=operator->:member",
    // v_decltype
    "60:66-60:69  member  'get' -> (dependent) in=R@60:50 held def=2",
    "60:66-60:69  member  'get' def=State::get@5:26",
    "60:66-60:69  member  'get' def=State::get@6:26",
    "60:66-60:69  member  'get' -> State::get<int>@5:26 found=State::get@5:26 spec=v_decltype<int>@60:24",
    "60:64-60:66  operator  '->' -> Ref::operator->@14:31 in=R@60:50 how=member routes=none search=operator->:member",
    // v_dep_arg
    "61:58-61:61  member  'get' -> (dependent) in=v_dep_arg@61:24 def=2",
    "61:58-61:61  member  'get' def=State::get@5:26",
    "61:58-61:61  member  'get' def=State::get@6:26",
    "61:58-61:61  member  'get' -> State::get<int>@6:26 found=State::get@6:26 spec=v_dep_arg<int>@61:24",
    "61:56-61:58  operator  '->' -> Ref::operator->@14:31 in=v_dep_arg@61:24 how=member routes=none search=operator->:member",
    // v_noncall
    "63:16-63:20  member  'sget' -> (dependent) in=fp@63:8 def=1",
    "63:16-63:20  member  'sget' def=State::sget@7:33",
    "63:16-63:20  member  'sget' -> State::sget<int>@7:33 found=State::sget@7:33 spec=v_noncall<int>@62:24",
    "63:14-63:16  operator  '->' -> Ref::operator->@14:31 in=fp@63:8 how=member routes=none search=operator->:member",
    "64:27-64:28  member  'v' -> State::v@8:43 in=VP@64:9",
    "64:25-64:27  operator  '->' -> Ref::operator->@14:31 in=VP@64:9 how=member routes=none search=operator->:member",
    // v_qual_ovl (&, const &, &&)
    "68:13-68:16  member  'get' -> (dependent) in=v_qual_ovl@67:24 def=1",
    "68:13-68:16  member  'get' def=StateMut::get@12:26",
    "68:13-68:16  member  'get' -> StateMut::get<int>@12:26 found=StateMut::get@12:26 spec=v_qual_ovl<int>@67:24",
    "68:11-68:13  operator  '->' -> QualRef::operator->@35:13 in=v_qual_ovl@67:24 how=member routes=none search=operator->:member",
    "68:28-68:31  member  'get' -> (dependent) in=v_qual_ovl@67:24 def=2",
    "68:28-68:31  member  'get' def=State::get@5:26",
    "68:28-68:31  member  'get' def=State::get@6:26",
    "68:28-68:31  member  'get' -> State::get<int>@5:26 found=State::get@5:26 spec=v_qual_ovl<int>@67:24",
    "68:26-68:28  operator  '->' -> QualRef::operator->@36:16 in=v_qual_ovl@67:24 how=member routes=none search=operator->:member",
    "68:67-68:70  member  'get' -> (dependent) in=v_qual_ovl@67:24 def=2",
    "68:67-68:70  member  'get' def=State::get@5:26",
    "68:67-68:70  member  'get' def=State::get@6:26",
    "68:67-68:70  member  'get' -> State::get<int>@5:26 found=State::get@5:26 spec=v_qual_ovl<int>@67:24",
    "68:65-68:67  operator  '->' -> QualRef::operator->@37:10 in=v_qual_ovl@67:24 how=member routes=none search=operator->:member",
    // v_inherit
    "70:60-70:63  member  'get' -> (dependent) in=v_inherit@70:24 def=2",
    "70:60-70:63  member  'get' def=State::get@5:26",
    "70:60-70:63  member  'get' def=State::get@6:26",
    "70:60-70:63  member  'get' -> State::get<int>@5:26 found=State::get@5:26 spec=v_inherit<int>@70:24",
    "70:58-70:60  operator  '->' -> ArrowBase::operator->@41:10 in=v_inherit@70:24 how=member routes=none search=operator->:member",
    // v_using
    "71:56-71:59  member  'get' -> (dependent) in=v_using@71:24 def=2",
    "71:56-71:59  member  'get' def=State::get@5:26",
    "71:56-71:59  member  'get' def=State::get@6:26",
    "71:56-71:59  member  'get' -> State::get<int>@5:26 found=State::get@5:26 spec=v_using<int>@71:24",
    "71:54-71:56  operator  '->' -> ArrowBase::operator->@41:10 found=UsingRef::operator->@45:20 in=v_using@71:24 how=member routes=none search=operator->:member",
    // v_conv_arrow
    "72:65-72:68  member  'get' -> (dependent) in=v_conv_arrow@72:24 def=2",
    "72:65-72:68  member  'get' def=State::get@5:26",
    "72:65-72:68  member  'get' def=State::get@6:26",
    "72:65-72:68  member  'get' -> State::get<int>@5:26 found=State::get@5:26 spec=v_conv_arrow<int>@72:24",
    "72:63-72:65  operator  '->' -> ConvAndArrow::operator->@51:10 in=v_conv_arrow@72:24 how=member routes=none search=operator->:member",
    // v_defarg (default argument + body)
    "73:62-73:65  member  'get' -> (dependent) in=x@73:44 held def=2",
    "73:62-73:65  member  'get' def=State::get@5:26",
    "73:62-73:65  member  'get' def=State::get@6:26",
    "73:62-73:65  member  'get' -> State::get<int>@5:26 found=State::get@5:26 spec=v_defarg<int>@73:24",
    "73:60-73:62  operator  '->' -> Ref::operator->@14:31 in=x@73:44 how=member routes=none search=operator->:member",
    "73:84-73:87  member  'get' -> (dependent) in=v_defarg@73:24 def=2",
    "73:84-73:87  member  'get' def=State::get@5:26",
    "73:84-73:87  member  'get' def=State::get@6:26",
    "73:84-73:87  member  'get' -> State::get<int>@5:26 found=State::get@5:26 spec=v_defarg<int>@73:24",
    "73:82-73:84  operator  '->' -> Ref::operator->@14:31 in=v_defarg@73:24 how=member routes=none search=operator->:member",
    // v_req
    "74:61-74:64  member  'get' -> (dependent) in=v_req@74:25 def=2",
    "74:61-74:64  member  'get' def=State::get@5:26",
    "74:61-74:64  member  'get' def=State::get@6:26",
    "74:61-74:64  member  'get' -> State::get<int>@5:26 found=State::get@5:26 spec=v_req<int>@74:25",
    "74:59-74:61  operator  '->' -> Ref::operator->@14:31 in=v_req@74:25 how=member routes=none search=operator->:member",
    // v_uninst (uninstantiated pattern alone)
    "75:52-75:55  member  'get' -> (dependent) in=v_uninst@75:24 def=2",
    "75:52-75:55  member  'get' def=State::get@5:26",
    "75:52-75:55  member  'get' def=State::get@6:26",
    "75:50-75:52  operator  '->' -> Ref::operator->@14:31 in=v_uninst@75:24 how=member routes=none search=operator->:member",
    // v_two (two instantiations of the same pattern)
    "76:49-76:52  member  'get' -> (dependent) in=v_two@76:24 def=2",
    "76:49-76:52  member  'get' def=State::get@5:26",
    "76:49-76:52  member  'get' def=State::get@6:26",
    "76:49-76:52  member  'get' -> State::get<int>@5:26 found=State::get@5:26 spec=v_two<int>@76:24",
    "76:49-76:52  member  'get' -> State::get<long>@5:26 found=State::get@5:26 spec=v_two<long>@76:24",
    "76:47-76:49  operator  '->' -> Ref::operator->@14:31 in=v_two@76:24 how=member routes=none search=operator->:member",
    // W::has, W::via_this, W::by_addr
    "80:25-80:28  member  'get' -> (dependent) in=W::has@80:7 def=2",
    "80:25-80:28  member  'get' def=State::get@5:26",
    "80:25-80:28  member  'get' def=State::get@6:26",
    "80:25-80:28  member  'get' -> State::get<int>@5:26 found=State::get@5:26 spec=W<int>::has@80:7",
    "80:23-80:25  operator  '->' -> Ref::operator->@14:31 in=W::has@80:7 how=member routes=none search=operator->:member",
    "81:33-81:34  member  'm' -> W::m@79:7 in=W::via_this@81:7 would-be-dep",
    "81:36-81:39  member  'get' -> (dependent) in=W::via_this@81:7 def=2",
    "81:36-81:39  member  'get' def=State::get@5:26",
    "81:36-81:39  member  'get' def=State::get@6:26",
    "81:36-81:39  member  'get' -> State::get<int>@5:26 found=State::get@5:26 spec=W<int>::via_this@81:7",
    "81:34-81:36  operator  '->' -> Ref::operator->@14:31 in=W::via_this@81:7 how=member routes=none search=operator->:member",
    "82:29-82:31  member  'vp' -> State::vp@9:48 in=W::by_addr@82:7",
    "82:27-82:29  operator  '->' -> Ref::operator->@14:31 in=W::by_addr@82:7 how=member routes=none search=operator->:member",
    // Call sites in use()
    "93:3-93:4  template  'W' -> W@77:27 in=w@93:10 routes=ord(::->W@77:27)",
    "111:12-111:15  member  'has' -> W<int>::has@80:7 in=use@85:5",
    "112:12-112:20  member  'via_this' -> W<int>::via_this@81:7 in=use@85:5",
    "113:12-113:19  member  'by_addr' -> W<int>::by_addr@82:7 in=use@85:5",
];

#[test]
fn arrow_template_id_variants_matrix() {
    let (nk, wk) = dump_both_modes("wp5475-variants", "-std=c++20", VARIANTS_SRC);
    for (mode, dump) in [("no-keys", &nk), ("with-keys", &wk)] {
        assert_clean_dump(dump, &format!("variants ({mode})"));
        assert_exact_arrow_and_member_rows(
            dump,
            VARIANTS_EXACT_ROWS,
            &format!("variants ({mode})"),
        );
    }
}

#[test]
fn sfinae_failing_trial_leaves_no_instantiation_miss() {
    let src = "\
struct HasType { using type = int; };
struct State {
  template <class T, class = typename T::type> int get() const { return 1; }
};
struct Ref { State *p; State *operator->() const { return p; } };
template <class T> auto probe(Ref s, int) -> decltype(s->get<T>()) { return 1; }
template <class T> int probe(Ref, ...) { return 0; }
int use(Ref s) { return probe<int>(s, 0) + probe<HasType>(s, 0); }
";
    let (nk, wk) = dump_both_modes("wp5475-sfinae", "-std=c++17", src);
    for (mode, dump) in [("no-keys", &nk), ("with-keys", &wk)] {
        for line in dump.lines() {
            assert!(
                !(line.starts_with("spec-miss ") && line.contains("frame=instantiation")),
                "sfinae ({mode}): unexpected instantiation-frame spec-miss: {line}\n{dump}"
            );
            assert!(
                !(line.contains("operator  '->'") && line.contains("(unresolved)")),
                "sfinae ({mode}): unexpected unresolved arrow operator: {line}\n{dump}"
            );
        }
    }
    let no_keys_rows = &[
        "6:58-6:61  member  'get' -> (dependent) in=probe@6:25 held def=1",
        "6:58-6:61  member  'get' def=State::get@3:52",
        "6:58-6:61  member  'get' -> State::get<HasType, int>@3:52 found=State::get@3:52 spec=probe<HasType>@6:25",
        "6:56-6:58  operator  '->' -> Ref::operator->@5:31 in=probe@6:25 how=member routes=none search=operator->:member",
    ];
    assert_exact_arrow_and_member_rows(&nk, no_keys_rows, "sfinae (no-keys)");

    let with_keys_rows = &[
        "6:58-6:61  member  'get' -> (dependent) in=probe@6:25 held def=1",
        "6:58-6:61  member  'get' def=State::get@3:52",
        "6:58-6:61  member  'get' -> State::get<HasType, int>@3:52 found=State::get@3:52 spec=probe<HasType>@6:25",
        "6:58-6:61  member  'get' -> (unresolved) key=deduce:probe(Ref, int) -> decltype(function-parameter-0-0:Ref->->get<type-parameter-0-0>()) template<type-parameter-0-0><int>#signature/e1 naming=State@2:8 failed",
        "6:56-6:58  operator  '->' -> Ref::operator->@5:31 in=probe@6:25 how=member routes=none search=operator->:member",
    ];
    assert_exact_arrow_and_member_rows(&wk, with_keys_rows, "sfinae (with-keys)");
    assert!(
        !wk.lines().any(|l| l.starts_with("spec-miss ")),
        "sfinae (with-keys): unexpected spec-miss:\n{wk}"
    );
}

#[test]
fn controls_and_dependent_object_stay_intact() {
    let src = "\
struct State {
  template <class T> int get() const { return 0; }
  int plain(int) const { return 0; }
};
struct Ref { State *p; State *operator->() const { return p; } };
template <class T> struct Ptr { T *p; T *operator->() const { return p; } };
template <class T> struct Inner { template <class U> int get() const { return 0; } };

template <class T> int c_raw(State *s) { return s->get<T>(); }
template <class T> int c_plain(Ref s) { return s->plain(T()); }
template <class T> int c_nondep(Ref s) { return s->get<int>(); }
template <class T, class P> int c_dep_obj(P s) { return s->template get<T>(); }
template <class T> struct Holder {
  Ptr<Inner<T>> m;
  template <class U> int c_dep_member() { return m->template get<U>(); }
};

int use(State *p, Ref s, Holder<int> h) {
  return c_raw<int>(p) + c_plain<int>(s) + c_nondep<int>(s)
       + c_dep_obj<int>(s) + h.c_dep_member<int>();
}
";
    let expected = &[
        // Raw pointer control
        "9:52-9:55  member  'get' -> (dependent) in=c_raw@9:24 def=1",
        "9:52-9:55  member  'get' def=State::get@2:26",
        "9:52-9:55  member  'get' -> State::get<int>@2:26 found=State::get@2:26 spec=c_raw<int>@9:24",
        // Non-template member control
        "10:51-10:56  member  'plain' -> State::plain@3:7 in=c_plain@10:24",
        "10:49-10:51  operator  '->' -> Ref::operator->@5:31 in=c_plain@10:24 how=member routes=none search=operator->:member",
        // Non-dependent explicit template-id control
        "11:52-11:55  member  'get' -> State::get<int>@2:26 found=State::get@2:26 in=c_nondep@11:24",
        "11:50-11:52  operator  '->' -> Ref::operator->@5:31 in=c_nondep@11:24 how=member routes=none search=operator->:member",
        // Dependent object control: -> stays per-instantiation
        "12:69-12:72  template  'get' -> (dependent) in=c_dep_obj@12:33",
        "12:69-12:72  template  'get' -> State::get<int>@2:26 found=State::get@2:26 spec=c_dep_obj<int, Ref>@12:33",
        "12:58-12:60  operator  '->' -> (dependent) in=c_dep_obj@12:33 search=operator->:per-instantiation(member)",
        "12:58-12:60  operator  '->' -> Ref::operator->@5:31 spec=c_dep_obj<int, Ref>@12:33 how=member routes=none search=operator->:member",
        // Dependent-type member Ptr<Inner<T>> control: -> stays per-instantiation
        "14:7-14:12  template  'Inner' -> Inner@7:27 in=Holder::m@14:17 routes=ord(::->Inner@7:27)",
        "14:3-14:6  template  'Ptr' -> Ptr@6:27 in=Holder::m@14:17 routes=ord(::->Ptr@6:27)",
        "15:62-15:65  template  'get' -> (dependent) in=Holder::c_dep_member@15:26",
        "15:62-15:65  template  'get' -> Inner<int>::get<int>@7:58 found=Inner<int>::get@7:58 spec=Holder<int>::c_dep_member<int>@15:26",
        "15:51-15:53  operator  '->' -> (dependent) in=Holder::c_dep_member@15:26 search=operator->:per-instantiation(member)",
        "15:51-15:53  operator  '->' -> Ptr<Inner<int>>::operator->@6:42 spec=Holder<int>::c_dep_member<int>@15:26 how=member routes=none search=operator->:member",
        // Call site in use()
        "18:26-18:32  template  'Holder' -> Holder@13:27 in=h@18:38 routes=ord(::->Holder@13:27)",
        "20:32-20:44  member  'c_dep_member' -> Holder<int>::c_dep_member<int>@15:26 found=Holder<int>::c_dep_member@15:26 in=use@18:5",
    ];
    let (nk, wk) = dump_both_modes("wp5475-controls", "-std=c++17", src);
    for (mode, dump) in [("no-keys", &nk), ("with-keys", &wk)] {
        assert_clean_dump(dump, &format!("controls ({mode})"));
        assert_exact_arrow_and_member_rows(dump, expected, &format!("controls ({mode})"));
    }
}

const ROUND_TRIP_HDR: &str = "\
template <class T> struct Ptr { T *p; T *operator->() const { return p; } };
struct State {
  template <class T> int get() const { return 0; }
  template <class T> static constexpr int v = 1;
};
struct Ref { State *p; State *operator->() const { return p; } };
struct Ref2 { Ref r; Ref operator->() const { return r; } };
template <class T> int has(Ref s) { return s->get<T>(); }
template <class T> int has2(Ref2 s) { return s->get<T>(); }
template <class T> int has_var(Ref s) { return s->v<T>; }
template <class T> struct Expected {
  Ptr<State> *storage;
  template <class E> int errorGet() const { return (*storage)->template get<E>(); }
};
";

const ROUND_TRIP_MAIN: &str = "\
int use(Ref s, Ref2 s2, Expected<int> e) {
  return has<int>(s) + has2<int>(s2) + has_var<int>(s) + e.errorGet<long>();
}
";

#[test]
fn pch_snapshot_round_trip() {
    for keys in [false, true] {
        let dir = scratch(if keys { "wp5475-pch-keys" } else { "wp5475-pch" });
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
        assert_clean_dump(&plain.stdout, "pch plain");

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
export module arrow_tid;
export template <class T> struct Ptr { T *p; T *operator->() const { return p; } };
export struct State {
  template <class T> int get() const { return 0; }
  template <class T> static constexpr int v = 1;
};
export struct Ref { State *p; State *operator->() const { return p; } };
export struct Ref2 { Ref r; Ref operator->() const { return r; } };
export template <class T> int has(Ref s) { return s->get<T>(); }
export template <class T> int has2(Ref2 s) { return s->get<T>(); }
export template <class T> int has_var(Ref s) { return s->v<T>; }
export template <class T> struct Expected {
  Ptr<State> *storage;
  template <class E> int errorGet() const { return (*storage)->template get<E>(); }
};
";

const MODULE_EXACT_ROWS: &[&str] = &[
    "arrow_tid.cppm:9:54-9:57  member  'get' -> (dependent) in=has@arrow_tid.cppm:9:31 def=1",
    "arrow_tid.cppm:9:54-9:57  member  'get' def=State::get@arrow_tid.cppm:4:26",
    "arrow_tid.cppm:9:54-9:57  member  'get' -> State::get<int>@arrow_tid.cppm:4:26 found=State::get@arrow_tid.cppm:4:26 spec=has<int>@arrow_tid.cppm:9:31",
    "arrow_tid.cppm:9:52-9:54  operator  '->' -> Ref::operator->@arrow_tid.cppm:7:38 in=has@arrow_tid.cppm:9:31 how=member routes=none search=operator->:member",
    "arrow_tid.cppm:10:56-10:59  member  'get' -> (dependent) in=has2@arrow_tid.cppm:10:31 def=1",
    "arrow_tid.cppm:10:56-10:59  member  'get' def=State::get@arrow_tid.cppm:4:26",
    "arrow_tid.cppm:10:56-10:59  member  'get' -> State::get<int>@arrow_tid.cppm:4:26 found=State::get@arrow_tid.cppm:4:26 spec=has2<int>@arrow_tid.cppm:10:31",
    "arrow_tid.cppm:10:54-10:56  operator  '->' -> Ref2::operator->@arrow_tid.cppm:8:33 in=has2@arrow_tid.cppm:10:31 how=member routes=none search=operator->:member",
    "arrow_tid.cppm:10:54-10:56  operator  '->' -> Ref::operator->@arrow_tid.cppm:7:38 in=has2@arrow_tid.cppm:10:31 how=member routes=none search=operator->:member",
    "arrow_tid.cppm:11:58-11:59  member  'v' -> State::v@arrow_tid.cppm:5:43 in=has_var@arrow_tid.cppm:11:31",
    "arrow_tid.cppm:11:56-11:58  operator  '->' -> Ref::operator->@arrow_tid.cppm:7:38 in=has_var@arrow_tid.cppm:11:31 how=member routes=none search=operator->:member",
    "arrow_tid.cppm:13:3-13:6  template  'Ptr' -> Ptr@arrow_tid.cppm:2:34 in=Expected::storage@arrow_tid.cppm:13:15 routes=ord(::->Ptr@arrow_tid.cppm:2:34)",
    "arrow_tid.cppm:14:73-14:76  template  'get' -> (dependent) in=Expected::errorGet@arrow_tid.cppm:14:26 def=1",
    "arrow_tid.cppm:14:73-14:76  template  'get' def=State::get@arrow_tid.cppm:4:26",
    "arrow_tid.cppm:14:73-14:76  template  'get' -> State::get<long>@arrow_tid.cppm:4:26 found=State::get@arrow_tid.cppm:4:26 spec=Expected<int>::errorGet<long>@arrow_tid.cppm:14:26",
    "arrow_tid.cppm:14:62-14:64  operator  '->' -> Ptr<State>::operator->@arrow_tid.cppm:2:49 in=Expected::errorGet@arrow_tid.cppm:14:26 how=member routes=none search=operator->:member",
    "2:25-2:33  template  'Expected' -> Expected@arrow_tid.cppm:12:34 in=e@2:39 routes=ord(::->Expected@arrow_tid.cppm:12:34)",
    "3:60-3:68  member  'errorGet' -> Expected<int>::errorGet<long>@arrow_tid.cppm:14:26 found=Expected<int>::errorGet@arrow_tid.cppm:14:26 in=use@2:5",
];

#[test]
fn module_image_round_trip() {
    let imp_src = "\
import arrow_tid;
int use(Ref s, Ref2 s2, Expected<int> e) {
  return has<int>(s) + has2<int>(s2) + has_var<int>(s) + e.errorGet<long>();
}
";
    for keys in [false, true] {
        let dir = scratch(if keys { "wp5475-mod-keys" } else { "wp5475-mod" });
        std::fs::write(dir.join("arrow_tid.cppm"), MODULE_SRC).unwrap();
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
                "arrow_tid.cppm",
                "-o",
                "arrow_tid.pcm",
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
                "-fmodule-file=arrow_tid=arrow_tid.pcm",
                "imp.cpp",
            ],
        );
        assert_eq!(via_img.code, 0, "{}", via_img.stderr);
        assert!(
            via_img.stderr.contains("imported 'arrow_tid' from its declaration image"),
            "{}",
            via_img.stderr
        );
        assert_clean_dump(&via_img.stdout, &format!("module image (keys={keys})"));
        assert_exact_arrow_and_member_rows(
            &via_img.stdout,
            MODULE_EXACT_ROWS,
            &format!("module image (keys={keys})"),
        );
    }
}

#[test]
fn ill_formed_operator_arrow_diagnosed_at_definition() {
    let cases = [
        (
            "incomplete",
            "struct Ref;\ntemplate <class T> int f(Ref &s) { return s->get<T>(); }\n",
            "incomplete type 'Ref'",
        ),
        (
            "no-arrow",
            "struct NoArrow { int x; };\ntemplate <class T> int f(NoArrow s) { return s->get<T>(); }\n",
            "not a pointer",
        ),
        (
            "inaccessible",
            "struct State { template <class T> int get() const { return 0; } };\n\
             class Priv { State *p; State *operator->() const { return p; } };\n\
             template <class T> int f(Priv s) { return s->get<T>(); }\n",
            "'operator->' is a private member of 'Priv'",
        ),
        (
            "deleted",
            "struct State { template <class T> int get() const { return 0; } };\n\
             struct Del { State *operator->() const = delete; };\n\
             template <class T> int f(Del s) { return s->get<T>(); }\n",
            "deleted operator '->'",
        ),
        (
            "ambiguous",
            "struct State { template <class T> int get() const { return 0; } };\n\
             struct A { State *operator->() const; };\n\
             struct B { State *operator->() const; };\n\
             struct Amb : A, B {};\n\
             template <class T> int f(Amb s) { return s->get<T>(); }\n",
            "member 'operator->' found in multiple base classes",
        ),
    ];
    for (name, src, expected) in cases {
        let dir = scratch(&format!("wp5475-diag-{name}"));
        std::fs::write(dir.join("d.cpp"), src).unwrap();
        let out = run_kiln(&dir, &["-std=c++17", "-fsyntax-only", "d.cpp"]);
        assert_ne!(out.code, 0, "{name}: expected compile error");
        assert!(
            out.stderr.contains(expected),
            "{name}: expected {expected:?} in stderr:\n{}",
            out.stderr
        );
    }
}

#[test]
fn inaccessible_operator_arrow_per_instantiation_diagnostics() {
    let inst_cases = [
        (
            "member-fn",
            "\
struct State { template <class T> int get() const { return 0; } };
class Ref { State *p; State *operator->() const { return p; } public: Ref(State *q) : p(q) {} };
template <class T> int has(Ref s) { return s->get<T>(); }
int use(State *q) { return has<int>(Ref(q)); }
",
        ),
        (
            "template-kw",
            "\
struct State { template <class T> int get() const { return 0; } };
class Ref { State *p; State *operator->() const { return p; } public: Ref(State *q) : p(q) {} };
template <class T> int has(Ref s) { return s->template get<T>(); }
int use(State *q) { return has<int>(Ref(q)); }
",
        ),
        (
            "member-var",
            "\
struct State { template <class T> static constexpr int v = 1; };
class Ref { State *p; State *operator->() const { return p; } public: Ref(State *q) : p(q) {} };
template <class T> int has(Ref s) { return s->v<T>; }
int use(State *q) { return has<int>(Ref(q)); }
",
        ),
    ];
    for (name, src) in inst_cases {
        let dir = scratch(&format!("wp5475-inacc-{name}"));
        std::fs::write(dir.join("d.cpp"), src).unwrap();
        let out = run_kiln(&dir, &["-std=c++17", "-fsyntax-only", "d.cpp"]);
        assert_ne!(out.code, 0, "{name}: expected compile error");
        let errs: Vec<&str> = out.stderr.lines().filter(|l| l.contains(": error:")).collect();
        assert_eq!(
            errs,
            vec![
                "d.cpp:3:45: error: 'operator->' is a private member of 'Ref'",
                "d.cpp:3:45: error: 'operator->' is a private member of 'Ref'",
            ],
            "{name}: expected 2 errors at d.cpp:3:45:\n{}",
            out.stderr
        );
        assert!(
            out.stderr.contains(
                "d.cpp:4:28: note: in instantiation of function template specialization 'has<int>' requested here"
            ),
            "{name}: missing instantiation note:\n{}",
            out.stderr
        );
    }
}

/// Friend specialization: befriended `X<int>` compiles cleanly; unbefriended `X<long>` is rejected.
#[test]
fn inaccessible_operator_arrow_friend_specialization() {
    let friend_base = "\
struct State { template <class T> int get() const { return 0; } };
template <class T> struct X;
class Ref {
  State *p;
  State *operator->() const { return p; }
  friend struct X<int>;
public:
  Ref(State *q) : p(q) {}
};
template <class T> struct X {
  int f(Ref s) { return s->get<T>(); }
};
";
    let dir_ok = scratch("wp5475-inacc-friend-ok");
    std::fs::write(
        dir_ok.join("d.cpp"),
        format!("{friend_base}int use(State *q) {{ X<int> xi; return xi.f(Ref(q)); }}\n"),
    )
    .unwrap();
    let ok = run_kiln(&dir_ok, &["-std=c++17", "-fsyntax-only", "d.cpp"]);
    assert_eq!(ok.code, 0, "friend X<int> should compile cleanly:\n{}", ok.stderr);

    let dir_bad = scratch("wp5475-inacc-friend-bad");
    std::fs::write(
        dir_bad.join("d.cpp"),
        format!(
            "{friend_base}int use(State *q) {{\n  X<int> xi;\n  X<long> xl;\n  return xi.f(Ref(q)) + xl.f(Ref(q));\n}}\n"
        ),
    )
    .unwrap();
    let bad = run_kiln(&dir_bad, &["-std=c++17", "-fsyntax-only", "d.cpp"]);
    assert_ne!(bad.code, 0, "unbefriended X<long> must fail");
    let errs: Vec<&str> = bad.stderr.lines().filter(|l| l.contains(": error:")).collect();
    assert_eq!(
        errs,
        vec!["d.cpp:11:26: error: 'operator->' is a private member of 'Ref'"],
        "expected exactly 1 error at d.cpp:11:26 for X<long>:\n{}",
        bad.stderr
    );
    assert!(
        bad.stderr.contains(
            "d.cpp:16:28: note: in instantiation of member function 'X<long>::f' requested here"
        ),
        "missing X<long>::f instantiation note:\n{}",
        bad.stderr
    );
    assert!(
        !bad.stderr.contains("X<int>"),
        "befriended X<int> should not appear in diagnostics:\n{}",
        bad.stderr
    );
}

/// A known gap (WP-5614): a failed partial match whose `->` stands before a
/// splice names no `->`, not even the `operator->` it called (spec/ast.md
/// §18.14.12). The `->` is listed as a skipped place and charged (§18.14.15).
/// The match of the twin with a name has the row; it is charged for the `T`
/// that is its first argument, which is listed as skipped too. A match that succeeds and a satisfied constraint are charged for the
/// `->`. The other forms are in `failed-attempt-arrow-splice.cpp`.
#[test]
fn a_splice_access_does_not_name_its_operator_arrow() {
    let dir = scratch("splice-operator-arrow");
    std::fs::write(
        dir.join("t.cpp"),
        "template <class...> using void_t = void;\n\
         template <class T> T dv() noexcept;\n\
         struct S { int size; };\n\
         struct Z { int other; };\n\
         struct ToZ { Z *operator->(); };\n\
         template <class T, class = void> struct Sp { static constexpr bool v = false; };\n\
         template <class T> struct Sp<T, void_t<decltype(dv<T>()->[:^^S::size:])>> {};\n\
         template <class T, class = void> struct Tw { static constexpr bool v = false; };\n\
         template <class T> struct Tw<T, void_t<decltype(dv<T>()->size)>> {};\n\
         template <class T> concept SpSat = requires { dv<T>()->[:^^S::size:]; };\n\
         static_assert(!Sp<ToZ>::v && !Tw<ToZ>::v);\n\
         template struct Sp<S *>;\n\
         static_assert(SpSat<S *>);\n",
    )
    .unwrap();
    let out = run_kiln(
        &dir,
        &[
            "-std=c++26",
            "-freflection",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "t.cpp",
        ],
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    for (key, args, rows, skipped, named) in [
        ("key=partial:Sp@", "<ToZ, void>", 1, "7:56", 0),
        ("key=partial:Tw@", "<ToZ, void>", 3, "9:30", 1),
    ] {
        let of: Vec<_> =
            out.stdout.lines().filter(|l| l.contains(key) && l.contains(args)).collect();
        let summary = format!(" rows={rows} unaccounted=1 failed cert=0");
        assert_eq!(of.iter().filter(|l| l.ends_with(&summary)).count(), 1, "{of:#?}");
        let place = format!(" skipped-at={skipped} reason=unknown");
        assert_eq!(of.iter().filter(|l| l.ends_with(&place)).count(), 1, "{of:#?}");
        let arrow = "operator  '->' -> ToZ::operator->@";
        assert_eq!(of.iter().filter(|l| l.contains(arrow)).count(), named, "{of:#?}");
    }
    // A match that succeeds and a satisfied constraint are charged for the `->`.
    for key in ["key=partial:Sp@", "key=sat:SpSat@"] {
        let of: Vec<_> =
            out.stdout.lines().filter(|l| l.contains(key) && l.contains("<S *")).collect();
        let charge = |l: &&&str| l.contains("unaccounted-silent=") && l.ends_with("operator '->'");
        assert_eq!(of.iter().filter(charge).count(), 1, "{of:#?}");
        assert_eq!(of.iter().filter(|l| l.ends_with(" cert=0")).count(), 1, "{of:#?}");
    }
}
