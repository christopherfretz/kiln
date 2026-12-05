// [temp.friend], [temp.constr.decl]: unsatisfied hidden friend constraints
// naming `sizeof(In)` or `sizeof(S)` fail overload resolution at call time
// (both template and non-template hidden friends, prefix and trailing
// requires-clauses), while class instantiation itself succeeds (WP-4386).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 35:3 error "no matching function for call to 'ft'"
//@ diag: 22:63 note "candidate template ignored: constraints not satisfied [with U = int]"
//@ diag: 22:34 note "(4 == 0) evaluated to false"
//@ diag: 36:3 error "no matching function for call to 'ft_trail'"
//@ diag: 23:36 note "candidate template ignored: constraints not satisfied [with U = int]"
//@ diag: 23:62 note "(4 == 0) evaluated to false"
//@ diag: 37:3 error "no matching function for call to 'fnt'"
//@ diag: 24:17 note "candidate function not viable: constraints not satisfied"
//@ diag: 24:35 note "(4 == 0) evaluated to false"
//@ diag: 39:3 error "no matching function for call to 'fs'"
//@ diag: 30:60 note "candidate template ignored: constraints not satisfied [with U = int]"
//@ diag: 30:32 note "because 'sizeof(S<int>) == 0' (4 == 0) evaluated to false"
template <class T> struct OutF {
  struct In {
    int x;
    template <class U> requires (sizeof(In) == 0) friend void ft(In, U) {}
    template <class U> friend void ft_trail(In, U) requires (sizeof(In) == 0) {}
    friend void fnt(In) requires (sizeof(In) == 0) {}
  };
};

template <class T> struct S {
  int x;
  template <class U> requires (sizeof(S) == 0) friend void fs(S, U) {}
};

void use() {
  OutF<int>::In a;
  ft(a, 1);
  ft_trail(a, 1);
  fnt(a);
  S<int> s;
  fs(s, 1);
}
