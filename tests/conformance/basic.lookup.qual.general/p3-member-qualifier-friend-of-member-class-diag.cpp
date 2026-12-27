// The parts of such a friend's declaration that are parsed in the class `M`, and a class of
// the friend's own: there `M` and `L` are the current instantiation and have no base, so
// `A` is an error at the definition, for clang 19 and 22 and g++ 13, 14 and 16.1 (WP-5817).
//@ expect: compile-fail
//@ diag: 10 error "use of undeclared identifier 'A'"
//@ diag: 11 error "use of undeclared identifier 'A'"
//@ diag: 13 error "use of undeclared identifier 'A'"
template <class T> struct C {
  struct M {
    friend auto result(M *m) -> decltype(m->A::m()) { return 0; }
    friend int arg(M *m, int i = sizeof(((M *)0)->A::m())) { return 0; }
    friend int local(M *m) {
      struct L { int g() { return this->A::m(); } };
      return 0;
    }
  };
};
