// [basic.lookup.qual.general]/4.2, [temp.dep.type]/1: in `p->S::A::~B()`,
// the destructor type-name after `~` is looked up in the prefix `S`,
// including when `S` names the current instantiation (`E`, `E<T>`,
// `EPartial<T*>`, `Outer<T>::Inner`, `Outer<T>::InnerTmpl<U>`, or an alias
// naming it) or a non-template class, taking precedence over local aliases
// and non-injected members of `A` (WP-4711).
//@ expect: run
//@ strict-diags
//@ stdout: dtor=20

extern "C" int printf(const char*, ...);
inline void* operator new(__SIZE_TYPE__, void* p) noexcept { return p; }

int destroyed = 0;

struct Other {
  ~Other() { destroyed += 1000; }
};

struct Impl {
  using A = Other;
  ~Impl() { ++destroyed; }
};

template <class T>
struct E {
  using A = Impl;
  using B = A;
  using Self = E<T>;
  template <class U>
  using SelfT = E<U>;

  void f_injected(Impl* p) {
    using A = Other;
    p->E::A::~A();
  }
  void f_spec(Impl* p) {
    using A = Other;
    p->E<T>::A::~A();
  }
  void f_alias_of_alias(Impl* p) {
    using B = Other;
    p->E::B::~B();
  }
  void f_cross_alias(Impl* p) {
    using B = Other;
    p->E::A::~B();
  }
  void f_self_typedef(Impl* p) {
    using A = Other;
    p->Self::A::~A();
  }
  void f_self_alias_tmpl(Impl* p) {
    using A = Other;
    p->SelfT<T>::A::~A();
  }
  template <class U>
  void mf(Impl* p) {
    using A = Other;
    p->E::A::~A();
  }
  template <class U>
  void mf_spec(Impl* p) {
    using A = Other;
    p->E<T>::A::~A();
  }
  void ool_injected(Impl* p);
  void ool_spec(Impl* p);
};

template <class T>
void E<T>::ool_injected(Impl* p) {
  using A = Other;
  p->E::A::~A();
}

template <class T>
void E<T>::ool_spec(Impl* p) {
  using A = Other;
  p->E<T>::A::~A();
}

template <class T>
struct EPartial;

template <class T>
struct EPartial<T*> {
  using A = Impl;
  void f_injected(Impl* p) {
    using A = Other;
    p->EPartial::A::~A();
  }
  void f_spec(Impl* p) {
    using A = Other;
    p->EPartial<T*>::A::~A();
  }
};

template <class T>
struct Outer {
  struct Inner {
    using A = Impl;
    void g_spec(Impl* p) {
      using A = Other;
      p->Outer<T>::Inner::A::~A();
    }
    void g_injected(Impl* p) {
      using A = Other;
      p->Outer::Inner::A::~A();
    }
    void g_short(Impl* p) {
      using A = Other;
      p->Inner::A::~A();
    }
    struct Deep {
      void m(Impl* p) {
        using A = Other;
        p->Outer<T>::Inner::A::~A();
      }
    };
  };

  template <class U>
  struct InnerTmpl {
    using A = Impl;
    void g(Impl* p) {
      using A = Other;
      p->Outer<T>::InnerTmpl<U>::A::~A();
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

template <class T>
struct Base {
  using A = Impl;
};

template <class T>
void df_base(typename Base<T>::A* p) {
  using A = Other;
  p->Base<T>::A::~A();
}

template <class T>
struct ScalarAndDep {
  using S = int;
  using D = T;
  void f_scalar(int* p) {
    using S = Other;
    p->ScalarAndDep::S::~S();
    p->ScalarAndDep<T>::S::~S();
  }
  void f_dep_spec(T* p) {
    using D = Other;
    p->ScalarAndDep<T>::D::~D();
  }
};

int main() {
  alignas(Impl) unsigned char buf[sizeof(Impl)];
  auto fresh = [&]() { return ::new (buf) Impl; };

  E<int> e;
  e.f_injected(fresh());
  e.f_spec(fresh());
  e.f_alias_of_alias(fresh());
  e.f_cross_alias(fresh());
  e.f_self_typedef(fresh());
  e.f_self_alias_tmpl(fresh());
  e.mf<double>(fresh());
  e.mf_spec<double>(fresh());
  e.ool_injected(fresh());
  e.ool_spec(fresh());

  EPartial<int*> ep;
  ep.f_injected(fresh());
  ep.f_spec(fresh());

  Outer<int>::Inner in;
  in.g_spec(fresh());
  in.g_injected(fresh());
  in.g_short(fresh());
  Outer<int>::Inner::Deep deep;
  deep.m(fresh());

  Outer<int>::InnerTmpl<double> it;
  it.g(fresh());

  NonTmpl nt;
  nt.f(fresh());

  df_base<int>(fresh());

  int x = 0;
  ScalarAndDep<Impl> sd;
  sd.f_scalar(&x);
  sd.f_dep_spec(fresh());
  printf("dtor=%d\n", destroyed);
  return 0;
}
