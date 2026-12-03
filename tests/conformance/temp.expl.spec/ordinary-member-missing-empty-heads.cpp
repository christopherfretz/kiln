// [temp.expl.spec]/5, 17: each implicit class specialization in the
// qualifier accounts for an empty template head. An ordinary member
// adds no head, and a missing one is diagnosed at its unqualified name.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 21:33 error "template specialization requires 'template<>'"
//@ diag: 22:32 error "template specialization requires 'template<>'"
//@ diag: 23:35 error "template specialization requires 'template<>'"
//@ diag: 24:33 error "template specialization requires 'template<>'"
//@ diag: 25:36 error "template specialization requires 'template<>'"
//@ diag: 26:34 error "template specialization requires 'template<>'"

template<class T> struct O {
  template<class U> struct I {
    void g();
    static int m;
    struct N;
    enum E : int;
  };
};
template<> void O<int>::I<int>::g() {}
template<> int O<int>::I<int>::m = 1;
template<> struct O<int>::I<int>::N {};
template<> enum O<int>::I<int>::E : int { V };
template<> struct O<long>::I<int>::N;
template<> enum O<long>::I<int>::E : int;
