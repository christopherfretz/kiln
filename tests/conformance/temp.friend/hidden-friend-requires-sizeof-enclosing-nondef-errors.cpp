// [temp.friend]/9: non-defining friend function template declarations whose
// constraints reference an enclosing templated class (`In`, `OutF::In`, `S`,
// `Out::Other`, `In::Inner`) are ill-formed at class definition time; a
// non-dependent class still rejects `sizeof(NonDep)` while incomplete
// (WP-4386).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 19:50 error "friend declaration with a constraint that depends on an enclosing template parameter must be a definition"
//@ diag: 20:65 error "friend declaration with a constraint that depends on an enclosing template parameter must be a definition"
//@ diag: 21:24 error "friend declaration with a constraint that depends on an enclosing template parameter must be a definition"
//@ diag: 22:66 error "friend declaration with a constraint that depends on an enclosing template parameter must be a definition"
//@ diag: 28:47 error "friend declaration with a constraint that depends on an enclosing template parameter must be a definition"
//@ diag: 29:63 error "friend declaration with a constraint that depends on an enclosing template parameter must be a definition"
//@ diag: 34:32 error "invalid application of 'sizeof' to an incomplete type 'NonDep'"
//@ diag: 32:8 note "definition of 'NonDep' is not complete until the closing '}'"
template <class T> struct OutF {
  struct In {
    struct Inner {};
    template <class U> requires (sizeof(In) > 0) friend void s6(In, U);
    template <class U> requires (sizeof(typename OutF::In) > 0) friend void s7(In, U);
    template <class U> friend void s8(In, U) requires (sizeof(In) > 0);
    template <class U> requires (sizeof(typename In::Inner) > 0) friend void s9(In, U);
  };
};

template <class T> struct S {
  struct Other {};
  template <class U> requires (sizeof(S) > 0) friend void f1(S, U);
  template <class U> requires (sizeof(typename S::Other) > 0) friend void f2(S, U);
};

struct NonDep {
  int x;
  template <class U> requires (sizeof(NonDep) > 0) friend void bad(NonDep, U) {}
};
