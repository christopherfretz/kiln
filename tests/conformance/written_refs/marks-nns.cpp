// Lookup-time marks (spec/ast.md §18.17.1, WP-3918) of the components of
// a nested-name-specifier after a template-id: `X<int>::Y` is looked up
// once `X<int>` is instantiated, so its mark admits the member class the
// instantiation made ([temp.inst]/3), at namespace scope, at block scope,
// in a statement that could be a declaration ([stmt.ambig]/1), and in an
// explicit specialization's declarator ([temp.expl.spec]/2). The parser's
// lookahead looks the name up in the template before that; the later
// lookup wins (a raw dump's `mark=#m` is never below `found-decl=#d`).
// The same holds for a member template named after `template`
// ([temp.names]/5): `W<char>::template M<int>::k`, in a declaration's
// type, and `W<long>{}.template h<int>()`, whose member lookup runs once
// its template arguments are parsed.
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
template <class P> struct W {
  template <class Q> struct M {
    static const int k = 3;
    using V = int;
  };
  template <class Q> int h() { return 1; }
};
int c = W<char>::template M<int>::k;
W<bool>::template M<int>::V c5 = 0;
int e = W<long>{}.template h<int>();
void g() {
  W<short>::template M<long>::V v2 = W<unsigned>::template M<char>::k;
  (void)v2;
}
