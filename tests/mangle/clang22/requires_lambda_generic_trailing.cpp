// WP-4624: Clang 22 names a trailing requirement closure in the call
// operator's scope. Clang 19 crashes mangling this case.
//@ requires: clang>=22

template<class T> requires requires { [] { return T{}; }; }
int z0(T) { return 0; }

template<class T> struct A {
  int f() {
    auto l = []<class U> requires requires { [] { return U{}; }; }
        (U u) { return 1; };
    return l(0);
  }
  static int g() {
    auto l = [](auto u) requires requires { [] { return decltype(u){}; }; }
        { return 2; };
    return l(0);
  }
};

template<class T> requires requires { [] { return T{}; }; }
int z(T) { return 3; }

int use() { return z0(0) + A<int>{}.f() + A<int>::g() + z(0); }

struct Ordinary {
  int run() {
    auto before = [] { return 1; };
    auto test = [](auto u) requires requires {
      [] { return decltype(u){}; };
      [] { return 2; };
    } { return u; };
    auto after = [] { return 3; };
    return before() + test(0) + after();
  }
};

int use_ordinary() { return Ordinary{}.run(); }
