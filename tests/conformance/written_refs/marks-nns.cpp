// Lookup-time marks (spec/ast.md §18.16.1, WP-3918) of the components of
// a nested-name-specifier after a template-id: `X<int>::Y` is looked up
// once `X<int>` is instantiated, so its mark admits the member class the
// instantiation made ([temp.inst]/3), at namespace scope, at block scope,
// in a statement that could be a declaration ([stmt.ambig]/1), and in an
// explicit specialization's declarator ([temp.expl.spec]/2). The parser's
// lookahead looks the name up in the template before that; the later
// lookup wins (a raw dump's `mark=#m` is never below `found-decl=#d`).
//@ written-refs: marks-nns.refs
//@ args: -fkiln-written-ref-marks
template <class T> struct X {
  struct Y {
    static const int z = 1;
    using V = int;
  };
};
int a = X<int>::Y::z;
struct T {
  T(int);
};
void f() {
  X<char>::Y::V v1 = 0;
  T t(X<long>::Y::z);
  (void)v1, (void)t;
}
template <class U> struct B {
  struct In {
    static int q;
  };
};
template <> int B<int>::In::q = 2;
