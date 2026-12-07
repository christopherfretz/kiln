// [basic.lookup.qual.general]/4.2: in `p->S::A::~B()`, lookup in the
// prefix `S` takes precedence over members (including the
// injected-class-name) of the class named by `A`, both for a non-template
// class prefix and a current-instantiation prefix (WP-4711).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 25:38 error "no member named '~Other' in 'Impl'"
//@ diag: 26:38 error "no member named '~Other' in 'Impl'"
//@ diag: 33:32 error "no member named '~Other' in 'Impl'"
//@ diag: 34:35 error "no member named '~Other' in 'Impl'"

struct Other {
  ~Other() {}
};

struct Impl {
  using B = Impl;
  ~Impl() {}
};

struct NonTmpl {
  using A = ::Impl;
  using B = Other;
  using Impl = Other;
  void f(::Impl* p) { p->NonTmpl::A::~B(); }
  void g(::Impl* p) { p->NonTmpl::A::~Impl(); }
};

template <class T>
struct E {
  using A = ::Impl;
  using B = Other;
  void f(::Impl* p) { p->E::A::~B(); }
  void g(::Impl* p) { p->E<T>::A::~B(); }
};

void use() {
  Impl i;
  NonTmpl n;
  n.f(&i);
  n.g(&i);
  E<int> e;
  e.f(&i);
  e.g(&i);
}
