template<class T> requires requires { [] { return T{}; }; }
int before(T) { return 1; }

namespace N {
template<class T> struct A {
  int ordinary() requires requires { [] { return T{}; }; [] { return T{}; }; } {
    bool b = requires { [] { return T{}; }; };
    return [] { return 2; }() + b;
  }
  int separate() requires (requires { [] { return T{}; }; } && requires { [] { return T{}; }; }) {
    return 3;
  }
  template<class U> int trailing(U) requires requires { [] { return U{}; }; } { return 4; }
  template<class U> requires requires { [] { return U{}; }; }
  int leading(U) { return 5; }
  friend int plain_friend(A) requires requires { [] { return T{}; }; } { return 6; }
  template<class U> friend int trailing_friend(A, U) requires requires { [] { return U{}; }; } { return 7; }
};

template<class T> struct B {
  template<class U> requires requires { [] { return U{}; }; }
  friend int leading_friend(B, U) { return 8; }
};
}

template<class T> int after(T) requires requires { [] { return T{}; }; } { return 9; }
namespace N {
template<class T> requires requires { [] { return T{}; }; } int after_in_namespace(T) { return 10; }
}
int use() {
  N::A<int> a;
  return before(0) + a.ordinary() + a.separate() + a.trailing(0) + a.leading(0)
       + plain_friend(a) + trailing_friend(a, 0) + leading_friend(N::B<int>{}, 0)
       + after(0) + N::after_in_namespace(0);
}
