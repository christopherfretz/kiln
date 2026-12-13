// Selected-constructor token-less rows (`TokenLessRole::SelectedCtor`,
// spec/ast.md §18.14.12, §18.15.2, WP-5013; C++ [class.base.init],
// [dcl.init.general]/16.6.2, [over.match.ctor], [except.handle], [expr.const]):
// - Template specialization mem-initializers (member, same-class move/copy,
//   and pack-expanded bases), direct-init, direct-list-init, functional casts,
//   `new T(x)`, default-init, value-init, `catch (T e)` exception handlers,
//   `consteval` constructors, and non-template direct-init / mem-init record
//   `selected-ctor -> <ctor>` with `how=member` (and `found=` for constructor
//   templates) and link their selection attempts to that proving `TokenLess`
//   place.
// - Sites where no constructor is selected (`__is_constructible`) fail closed
//   with `reason=unrecorded-selection`, and attempt-free constructors emit no
//   `selected-ctor` row.
//@ expect: compile-ok
//@ std: c++20
//@ requires: clang>=22
//@ args: -fkiln-written-ref-keys
//@ written-refs: selected-ctor-places.refs

struct Tag {};
struct NoMatch {};

struct M {
  M() = default;
  M(int);
  M(const M&);
  M(M&&);
  template <class T, class = typename T::nope> M(T&&);
};

struct N {
  N() = default;
  N(int);
  N(const N&);
  N(N&&);
  template <class T, class = typename T::nope> N(T&&);
};

struct Def {
  template <class T = int, class = typename T::nope> Def();
  template <class T = int> Def(int = 0);
};

struct TmplCtor {
  TmplCtor(const TmplCtor&);
  TmplCtor(TmplCtor&&);
  template <class T, class = typename T::nope> TmplCtor(T&&);
  template <class T> TmplCtor(const T&);
};

struct Plain {
  Plain(int);
};

struct Imm {
  consteval Imm(int) {}
  template <class T, class = typename T::nope> Imm(T&&);
};

template <class T> struct Box {
  T v;
  Box() : v(7) {}
};

template <class T> struct Holder {
  T v;
  template <class U> explicit Holder(U&& u) : v(static_cast<U&&>(u)) {}
};

template <class... Bs> struct Multi : Bs... {
  Multi() : Bs(1)... {}
};

template <class T> void mk() {
  T a(42);
  T b{43};
  (void)T(44);
  delete new T(45);
  (void)a;
  (void)b;
}

template <class T> void mk_default() {
  T d;
  (void)T();
  delete new T;
  (void)d;
}

template <class T> void ct() {
  try {
  } catch (T e) {
    (void)e;
  }
}

struct DirectMem {
  TmplCtor tc;
  DirectMem(Tag t) : tc(t) {}
};

static_assert(!__is_constructible(M, NoMatch));

void use(Tag t, M& m_ref) {
  Box<M> bm;
  Box<N> bn;
  Holder<M> hm(m_ref);
  Multi<M, N> multi;
  mk<M>();
  mk<N>();
  mk_default<Def>();
  ct<M>();
  Imm imm(1);
  (void)Imm(2);
  TmplCtor direct_tc(t);
  DirectMem dm(t);
  Plain p(1);
  (void)bm;
  (void)bn;
  (void)hm;
  (void)multi;
  (void)imm;
  (void)direct_tc;
  (void)dm;
  (void)p;
}
