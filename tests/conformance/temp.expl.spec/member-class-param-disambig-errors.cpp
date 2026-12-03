// [dcl.ambig.res]/1, [temp.expl.spec]/1: diagnostics for missing members and
// ill-formed template arguments inside parameter-vs-initializer disambiguation
// of explicit member class specializations (single diagnostic each, no
// duplicate diagnostics from lookahead scope annotation).
// WP-4149.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 26:25 error "no type named 'nonexistent' in 'O<1>::Regular'"
//@ diag: 27:8 error "use of undeclared identifier 'undeclared_arg'"

struct S {
  S(int);
};

template<int N> struct O {
  struct Regular;
};
template<> struct O<1>::Regular {
  static const int name = 1;
};
template<> struct O<2>::Regular {
  using name = int;
};

S s1(O<0 + 1>::Regular::nonexistent);
S s2(O<undeclared_arg>::Regular::name);
