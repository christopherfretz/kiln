// [expr.unary.op]/3, [expr.prim.this]/3: an unparenthesized `&C::m` naming a
// non-static member forms a pointer to member without needing an object, so it
// is valid in a static member function's (or static member function template's)
// trailing return type, noexcept-specifier, requires-clause, default argument,
// out-of-line definition, and body. Covers non-template classes, class
// templates (direct, inherited, dependent-base, and dependent-using members),
// overloaded member functions, member function templates, qualified operator
// and conversion ids, and explicit-object member functions.
//@ std: c++23
//@ expect: compile-ok
//@ strict-diags

struct Base {
  int field;
  void mf();
};

struct Extra {
  int e;
};

struct S : Base {
  int own;
  void omf();
  void ovl();
  void ovl(int);
  template <class V> void mt(V);
  template <unsigned long N> void nt();
  int operator+(int);
  operator int();
  template <class V> int operator()(V);
  void ef(this S&);

  static auto f_own() -> decltype(&S::own) { return &S::own; }
  static auto f_field() -> decltype(&S::field) { return &S::field; }
  static auto f_base_field() -> decltype(&Base::field) { return &Base::field; }
  static auto f_omf() -> decltype(&S::omf) { return &S::omf; }
  static auto f_mf() -> decltype(&S::mf) { return &S::mf; }
  static auto f_ovl() -> decltype(static_cast<void (S::*)()>(&S::ovl)) {
    return static_cast<void (S::*)()>(&S::ovl);
  }
  static auto f_mt() -> decltype(&S::mt<int>) { return &S::mt<int>; }
  static auto f_nt() -> decltype(&S::nt<sizeof(&S::own)>) {
    return &S::nt<sizeof(&S::own)>;
  }
  static auto f_op() -> decltype(&S::operator+) { return &S::operator+; }
  static auto f_conv() -> decltype(&S::operator int) { return &S::operator int; }
  static auto f_op_tmpl() -> decltype(&S::operator()<int>) {
    return &S::operator()<int>;
  }
  static auto f_ef() -> decltype(&S::ef) { return &S::ef; }

  static void f_noexcept_own() noexcept(noexcept(&S::own)) {}
  static void f_noexcept_ovl()
      noexcept(noexcept(static_cast<void (S::*)()>(&S::ovl))) {}
  static void f_noexcept_mt() noexcept(noexcept(&S::mt<int>)) {}

  template <class U>
  static auto f_req(U u) -> decltype(&S::own, U())
    requires(sizeof(&S::own) > 0)
  {
    return u;
  }

  static void f_def(int S::*p = &S::own) {
    auto q = &S::own;
    (void)p;
    (void)q;
  }

  static auto f_ool() -> decltype(&S::own);
  template <class U> static auto f_ool_tmpl(U) -> decltype(&S::own, U());
};

auto S::f_ool() -> decltype(&S::own) { return &S::own; }
template <class U> auto S::f_ool_tmpl(U) -> decltype(&S::own, U()) { return {}; }

template <class T> struct NoDep : Base {
  int own;
  T dep_own;
  void omf();
  void ovl();
  void ovl(int);
  template <class V> void mt(V);
  template <unsigned long N> void nt();

  static auto f_own() -> decltype(&NoDep::own) { return &NoDep::own; }
  static auto f_dep_own() -> decltype(&NoDep::dep_own) { return &NoDep::dep_own; }
  static auto f_field() -> decltype(&NoDep::field) { return &NoDep::field; }
  static auto f_base_field() -> decltype(&Base::field) { return &Base::field; }
  static auto f_omf() -> decltype(&NoDep::omf) { return &NoDep::omf; }
  static auto f_mf() -> decltype(&NoDep::mf) { return &NoDep::mf; }
  static auto f_mt() -> decltype(&NoDep::template mt<int>) {
    return &NoDep::template mt<int>;
  }
  static auto f_nt() -> decltype(&NoDep::template nt<sizeof(&NoDep::own)>) {
    return &NoDep::template nt<sizeof(&NoDep::own)>;
  }
  static void f_noexcept() noexcept(noexcept(&NoDep::own)) {}
  static void f_noexcept_ovl()
      noexcept(noexcept(static_cast<void (NoDep::*)()>(&NoDep::ovl))) {}

  template <class U>
  static auto g_own(U) -> decltype(&NoDep::own, U()) {
    return {};
  }
  template <class U>
  static auto g_field(U) -> decltype(&NoDep::field, U()) {
    return {};
  }
  template <class U>
  static auto g_base_field(U) -> decltype(&Base::field, U()) {
    return {};
  }
  template <class U>
  static auto g_omf(U) -> decltype(&NoDep::omf, U()) {
    return {};
  }
  template <class U>
  static auto g_mf(U) -> decltype(&NoDep::mf, U()) {
    return {};
  }
  template <class U>
  static auto g_ovl(U)
      -> decltype(static_cast<void (NoDep::*)()>(&NoDep::ovl), U()) {
    return {};
  }
  template <class U>
  static auto g_mt(U) -> decltype(&NoDep::template mt<U>, U()) {
    return {};
  }
  template <class U>
  static auto g_nt(U)
      -> decltype(&NoDep::template nt<sizeof(&NoDep::own)>, U()) {
    return {};
  }
  template <class U>
  static auto g_req(U u) -> U
    requires(sizeof(&NoDep::own) > 0)
  {
    return u;
  }

  template <class U> static auto g_ool(U) -> decltype(&NoDep::own, U());
  static auto h_ool() -> decltype(&NoDep::field);
};

template <class T>
template <class U>
auto NoDep<T>::g_ool(U) -> decltype(&NoDep::own, U()) {
  return {};
}

template <class T> auto NoDep<T>::h_ool() -> decltype(&NoDep::field) {
  return &Base::field;
}

template <class T> struct Dep : T, Base {
  int own;
  using T::e;

  template <class U>
  static auto g_field(U) -> decltype(&Dep::field, U()) {
    return {};
  }
  template <class U>
  static auto g_mf(U) -> decltype(&Dep::mf, U()) {
    return {};
  }
  template <class U>
  static auto g_own(U) -> decltype(&Dep::own, U()) {
    return {};
  }
  template <class U>
  static auto g_base_field(U) -> decltype(&Base::field, U()) {
    return {};
  }
  template <class U>
  static auto g_using(U) -> decltype(&Dep::e, U()) {
    return {};
  }
};

static_assert(__is_same(decltype(S::f_own()), int S::*));
static_assert(__is_same(decltype(S::f_field()), int Base::*));
static_assert(__is_same(decltype(S::f_omf()), void (S::*)()));
static_assert(__is_same(decltype(S::f_ef()), void (*)(S&)));
static_assert(__is_same(decltype(NoDep<int>::f_own()), int NoDep<int>::*));
static_assert(__is_same(decltype(NoDep<double>::f_dep_own()), double NoDep<double>::*));
static_assert(__is_same(decltype(NoDep<int>::f_field()), int Base::*));

int use() {
  (void)S::f_ool();
  (void)S::f_ool_tmpl(1);
  (void)S::f_req(1);
  S::f_def();
  NoDep<int>::f_noexcept();
  NoDep<int>::f_noexcept_ovl();
  (void)NoDep<int>::h_ool();
  return NoDep<int>::g_own(1) + NoDep<int>::g_field(1) +
         NoDep<int>::g_base_field(1) + NoDep<int>::g_omf(1) +
         NoDep<int>::g_mf(1) + NoDep<int>::g_ovl(1) + NoDep<int>::g_mt(1) +
         NoDep<int>::g_nt(1) + NoDep<int>::g_req(1) + NoDep<int>::g_ool(1) +
         Dep<Extra>::g_field(1) + Dep<Extra>::g_mf(1) + Dep<Extra>::g_own(1) +
         Dep<Extra>::g_base_field(1) + Dep<Extra>::g_using(1);
}
