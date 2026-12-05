// WP-4622. Clang 19 rebuilds lambdas while inspecting whether a
// friend template's [temp.friend]/9 constraint refers to its class.
// This changes the class numbering stream even for uncalled friends.

namespace Leading {
template<class T> struct A {
  template<class U> requires requires { [] { return U{}; }; }
  friend int first(A, U) { return 1; }
  template<class U> requires requires { [] { return U{}; }; }
  friend int second(A, U) { return 2; }
};
int use() { A<int> a; return second(a, 0) + first(a, 0); }
}

namespace Trailing {
template<class T> struct A {
  template<class U> friend int first(A, U)
    requires requires { [] { return U{}; }; } { return 1; }
  template<class U> friend int second(A, U)
    requires requires { [] { return U{}; }; } { return 2; }
};
int use() { A<int> a; return first(a, 0) + second(a, 0); }
}

namespace Mixed {
template<class T> struct A {
  template<class U> friend int first(A, U)
    requires requires { [] { return U{}; }; [] { return U{}; }; } { return 1; }
  template<class U> requires requires { [] { return U{}; }; }
  friend int second(A, U) { return 2; }
};
int use() { return second(A<int>{}, 0) + second(A<long>{}, 0); }
}

namespace Enclosing {
template<class T> struct A {
  template<class U> requires requires { [] { return T{}; }; }
  friend int first(A, U)
    requires requires { [] { return U{}; }; } { return 1; }
  template<class U> friend int second(A, U)
    requires requires { [] { return U{}; }; } { return 2; }
};
int use() { A<int> a; return first(a, 0) + second(a, 0); }
}

namespace TypeConstraint {
template<class, class> concept C = true;

template<class T> struct A {
  template<C<decltype([] {})> U> friend int first(A, U) { return 1; }
  friend int second(A, C<decltype([] {})> auto) { return 2; }
  template<class U> friend int third(A, U)
    requires requires { [] { return U{}; }; } { return 3; }
};
int use() { A<int> a; return first(a, 0) + second(a, 0) + third(a, 0); }
}

namespace Direct {
template<class T> struct A {
  template<class U> requires ([] { return sizeof(U) > 0; }())
  friend int first(A, U) { return 1; }
  template<class U> friend int second(A, U)
    requires ([] { return sizeof(U) > 0; }()) { return 2; }
};
int use() { A<int> a; return first(a, 0) + second(a, 0); }
}
