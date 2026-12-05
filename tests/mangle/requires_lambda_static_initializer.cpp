// WP-4623: a generic lambda's constraint in a class-template initializer
// uses two different numbering streams in Clang 19 and Clang 22.

template<class T> requires requires { [] { return T{}; }; }
int z0(T) { return 0; }

template<class T> struct A {
  static constexpr auto l = []<class U> requires requires { [] { return U{}; }; }
      (U) { return 1; };
  int f() requires requires { [] { return T{}; }; } { return l(0); }
};

template<class T> requires requires { [] { return T{}; }; }
int z(T) { return 3; }

int use() { return z0(0) + A<int>{}.f() + A<int>::l(0) + z(0); }

namespace controls {
struct PlainInitializer {
  static inline auto run = []<class U> requires requires { [] { return U{}; }; }
      (U) { return 1; };
};

template<class T> struct Initializer {
  int before() requires requires { [] { return T{}; }; } { return 1; }
  static inline auto first = []<class U> requires requires {
    [] { return T{}; };
    [] { return U{}; };
  } (U) { return 2; };
  static inline auto second = []<class U> requires requires { [] { return U{}; }; }
      (U) { return 3; };
  static inline auto direct = []<class U> requires ([] { return true; }())
      (U) { return 4; };
  int after() requires requires { [] { return T{}; }; } { return 5; }
};

int use() {
  Initializer<int> a;
  return a.before() + a.first(0) + a.second(0) + a.direct(0) + a.after() +
         PlainInitializer::run(0);
}
}
