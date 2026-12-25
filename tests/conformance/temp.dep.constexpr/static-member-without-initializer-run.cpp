// [temp.dep.constexpr]/2: a static data member of a class template that is
// not initialized in its class is value-dependent in the template, also
// after its definition: a template argument, a requires-clause, a
// static_assert, an array bound, a case label, an enumerator's value and
// `if constexpr` read it when the template is instantiated, with the
// value of that specialization (WP-6030).
//@ expect: run
//@ std: c++20
//@ stdout: 4 2 | 4 2 | 1 0 | 4 2 | 1 2 | 5 3 | 40 20 | 1 0 | 7 7 | 4
template <int N> struct Num { static constexpr int value = N; };
template <class T, int N> concept Sized = sizeof(T) >= N;
template <class M, class T> concept Clause = requires(M m, T t) { m.clause(t); };

template <class Z> struct M {
  static const int k;
  static const bool b;
  typedef Num<k> Early;
  template <class T> requires Sized<T, k> int clause(T) { return 1; }
  int argument();
  int bound() { static_assert(k > 1); int a[k] = {}; return sizeof(a) / sizeof(int); }
  int label(int i) {
    switch (i) {
    case k: return 1;
    case k + 1: return 2;
    }
    return 0;
  }
  int enumerator() { enum { e = k + 1 }; return e; }
  int branch() {
    if constexpr (k == 4) return 40;
    else return 20;
  }
  int conditional() { return b && k > 2; }
};
template <class Z> const int M<Z>::k = sizeof(Z);
template <class Z> const bool M<Z>::b = sizeof(Z) > 2;
template <class Z> int M<Z>::argument() { return Num<k>::value; }

// A class that is no template, in a class template.
template <class Z> struct Outer {
  struct Inner {
    static const int k;
    typedef Num<k> Early;
  };
};
template <class Z> const int Outer<Z>::Inner::k = sizeof(Z);

// With an initializer in the class it is not dependent.
template <class Z> struct Initialized {
  static const int k = 7;
  static constexpr int c = 7;
  static_assert(k == 7 && c == 7);
  static Num<k> f() { return {}; }
  static Num<c> g() { return {}; }
};

extern "C" int printf(const char *, ...);
int main() {
  typedef short S;
  M<int> i;
  M<S> s;
  printf("%d %d | %d %d | %d %d | ", M<int>::Early::value, M<S>::Early::value, i.argument(),
         s.argument(), i.clause(0), Clause<M<int>, char>);
  printf("%d %d | %d %d | %d %d | %d %d | ", i.bound(), s.bound(), i.label(4), s.label(3),
         i.enumerator(), s.enumerator(), i.branch(), s.branch());
  printf("%d %d | %d %d | %d\n", i.conditional(), s.conditional(), Initialized<int>::f().value,
         Initialized<int>::g().value, Outer<int>::Inner::Early::value);
}
