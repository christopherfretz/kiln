// [temp.param]/12 allows a default template argument on a friend function
// template definition, and on member templates and namespace-scope
// templates. A friend class template may redeclare a template that already
// has a default, or give its template-template parameter an inner default.
// Invalid cases are in the two friend-template-default-arg rejection tests.
//@ std: c++20
//@ expect: compile-ok
template <class T> struct R;
template <class T = int> struct Existing;
struct S {
  template <class T = int> friend int def(S, T = T()) { return 1; }
  template <class T> friend void decl(T);
  template <class T> friend struct R;
  template <class T = int> struct M {};
  template <class T = int> int mf() { return 2; }
};
template <class T> struct X {
  template <class U> friend struct Existing;
  template <template <class U = T> class TT> friend struct Y;
  template <class U = T, int N = 2> friend int z(X, U = U()) { return N; }
};
template <class T = long> struct R {};
int a = def(S{});
int b = z(X<int>{});
int c = S{}.mf();
S::M<> m;
R<> r;
Existing<>* e;
