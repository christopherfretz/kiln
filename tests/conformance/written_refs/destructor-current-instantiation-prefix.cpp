// Destructor-name lookup with a current-instantiation prefix
// (`[basic.lookup.qual.general]/4.2`, `[temp.dep.type]/1`, WP-4711) records
// both the tilde `member` row (`Impl::~Impl`) and the companion `type` row
// (`E::A` / `E::B` / `Outer::Inner::A` / `NonTmpl::A`) with the prefix
// qualifier (`InPrefix`) and accurate `found` / `how` provenance (WP-4668).
//@ std: c++20
//@ written-refs: destructor-current-instantiation-prefix.refs

struct Other {
  ~Other() {}
};

struct Impl {
  ~Impl() {}
};

struct BaseAliases {
  using ShadowA = Impl;
};

template <class T>
struct E : BaseAliases {
  using A = Impl;
  using B = A;
  using BaseAliases::ShadowA;

  void f_injected(Impl* p) {
    using A = Other;
    p->E::A::~A();
  }
  void f_spec(Impl* p) {
    using A = Other;
    p->E<T>::A::~A();
  }
  void f_aliases(Impl* p) {
    using B = Other;
    p->E::B::~B();
    p->E::A::~B();
  }
  void f_shadow(Impl* p) {
    using ShadowA = Other;
    p->E::ShadowA::~ShadowA();
  }
  template <class U>
  void mf(Impl* p) {
    using A = Other;
    p->E::A::~A();
    p->E<T>::A::~A();
  }
};

template <class T>
struct Outer {
  struct Inner {
    using A = Impl;
    void g(Impl* p) {
      using A = Other;
      p->Outer<T>::Inner::A::~A();
      p->Outer::Inner::A::~A();
      p->Inner::A::~A();
    }
  };
};

struct NonTmpl {
  using A = Impl;
  void f(Impl* p) {
    using A = Other;
    p->NonTmpl::A::~A();
  }
};

struct Base {
  ~Base() {}
};

struct Derived : Base {
  ~Derived() {}
};

using BaseAlias = Base;

template <class T>
void destroy_base_t(Derived* p) {
  p->Base::~Base();
  p->BaseAlias::~BaseAlias();
  p->BaseAlias::~Base();
  p->Base::~BaseAlias();
}

void use_all(Impl* p, Derived* d) {
  E<int> e;
  e.f_injected(p);
  e.f_spec(p);
  e.f_aliases(p);
  e.f_shadow(p);
  e.mf<double>(p);
  Outer<int>::Inner in;
  in.g(p);
  NonTmpl nt;
  nt.f(p);
  destroy_base_t<int>(d);
}
