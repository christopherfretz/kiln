// [temp.dep.type]/5.2: a friend defined in a member class `M` of a class template, with an
// object of `M`, which has no base. clang 19 and 22 go by the friend's own context, the
// namespace: there `M` is not the current instantiation, so its `A` is looked up when the
// friend is instantiated, which never happens here. g++ 13, 14 and 16.1 reject every line
// with an `A` (docs/status/deviations.md) (WP-5817).
//@ expect: compile-ok
template <class T> struct C {
  struct M {
    friend int body(M *m) { return m->A::m(); }
    friend int data(M &m) { return m.A::d; }
    template <class U> friend int tmpl(M *m, U) { return m->A::m(); }
    friend int spec(M *m) noexcept(noexcept(m->A::m())) { return 0; }
    friend int local(M *m) {
      struct L { int f(M *m) { return m->A::m(); } };
      return L().f(m);
    }
    friend int lambda(M *m) { return [](M *m) { return m->A::m(); }(m); }
    struct N {
      friend int outer(M *m, N *n) { return m->A::m() + n->A::m(); }
    };
  };
};
