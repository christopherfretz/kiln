// WP-4624: leading requirements in a generic lambda have separate numbering
// streams at Clang compatibility 22, independent of the surrounding body.

struct Ordinary {
  int f() {
    auto before = [] { return 1; };
    auto first = []<class U> requires requires {
      [] { return U{}; };
      [] { return U{}; };
    } (U) { return 2; };
    auto middle = [] { return 3; };
    auto second = []<class V> requires requires { [] { return V{}; }; }
        (V) { return 4; };
    auto after = [] { return 5; };
    return before() + first(0) + middle() + second(0) + after();
  }
};

template<class T> struct Templated {
  int f() {
    auto before = [] { return 1; };
    auto first = []<class U> requires requires {
      [] { return T{}; };
      [] { return U{}; };
    } (U) { return 2; };
    auto middle = [] { return 3; };
    auto second = []<class V> requires requires { [] { return T{}; }; }
        (V) { return 4; };
    auto after = [] { return 5; };
    return before() + first(0) + middle() + second(0) + after();
  }
};

int use() { return Ordinary{}.f() + Templated<int>{}.f(); }
