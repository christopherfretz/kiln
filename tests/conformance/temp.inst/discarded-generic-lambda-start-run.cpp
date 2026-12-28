// [stmt.if]/2, [temp.inst]/8 (WP-5852): the definition of a template written
// in a discarded statement (a generic lambda, also in another lambda or in a
// member function of a local class) starts no variable while nothing
// instantiates it, and does not move the start of one used later. Its instantiation does start what it names:
// called, called only through a pointer to function, from the initializer of a
// variable template or of a member. So does one written in a branch that is
// not discarded, or is not in the specialization. A default argument that a
// call in the discarded statement uses belongs to the statement in clang 22,
// not in clang 19.
//@ expect: run
//@ std: c++17
//@ strict-diags
extern "C" int printf(const char *, ...);
int order[32], n;
int start(int i) { return order[n++] = i; }
template <int N> struct Id {};
template <class T> struct X;
template <int N> struct X<Id<N>> { static int m; };
template <int N> int X<Id<N>>::m = start(N);
template <int N> int v = start(N);
template <class T> struct Inline {
  static inline int m = start(16);
};
template <class T> int g() { return X<T>::m; }
struct Any {
  int *p;
  template <class T> Any(T) : p(&X<T>::m) {}
};
template <class T> struct A {
  Any any = T();
  int z;
};

inline void never() {
  if constexpr (false) {
    A<Id<1>> first;
    (void)[](auto) { return X<Id<2>>::m + v<3> + X<Id<20>>::m; };
    (void)[](auto) { return [](auto) { return v<21>; }; };
    (void)[] { return [](auto) { return v<22>; }; };
    struct Q {
      auto f() { return [](auto) { return X<Id<4>>::m + v<23>; }; }
    };
  }
}
int later() {
  A<Id<1>> first{Id<1>(), 0};
  return *first.any.p + X<Id<2>>::m + v<3> + X<Id<4>>::m;
}

template <class T> auto variable = [](auto) { return X<T>::m + v<6>; };
struct Member {
  int i = [](auto) { return v<7>; }(0);
};
// Substituting the call operator's signature in a discarded statement
// must keep the default argument's uses for a later call of the same
// specialization. This time both defaults have to be evaluated.
int again() {
  auto first = [](auto, int i = v<17>) { return i; };
  auto second = [](auto a, int i = g<decltype(a)>()) { return i; };
  if constexpr (false) {
    first(0);
    second(Id<18>());
  }
  return first(0) + second(Id<18>());
}
inline int used() {
  if constexpr (false) {
    [](auto) { return v<5> + Inline<int>::m; }(0);
    [](auto) { return [](auto, int i = v<14>) { return i; }(0); }(0);
    [](auto, int i = v<15>) { return i; }(0);
  }
  return variable<Id<8>>(0) + Member{}.i;
}
inline int (*pointer())(int) {
  if constexpr (false) return nullptr;
  else return [](auto) { return v<9>; };
}
inline int in_taken() {
  if constexpr (true) return [](auto) { return v<10>; }(0);
  return 0;
}
template <class T> int depends() {
  if constexpr (sizeof(T) == 4) {
    struct Q {
      int f(int) { return v<11>; }
    };
    return [](auto) { return v<12>; }(0) + [] { return v<13>; }() + Q().f(0);
  } else {
    return 0;
  }
}

int main() {
  never();
  int sum = later() + used() + pointer()(0) + in_taken() + depends<int>();
  unsigned got = 0, want = 0;
  for (int i = 0; i < n; ++i) got |= 1u << order[i];
  for (int i = 1; i <= 14; ++i) want |= 1u << i;
  want |= (1u << 16) | (1u << 17) | (1u << 18);
#if __clang_major__ < 22
  want |= 1u << 15;
#endif
  if (got != want) printf("started %x, want %x\n", got, want);
  int in_order = 1;
  for (int i = 0; i < n; ++i)
    if (order[i] <= 4 && order[i] != in_order++) {
      printf("%d started before %d\n", order[i], in_order - 1);
      return 1;
    }
  return got != want || sum == 0 || again() != 35;
}
