// [stmt.if]/2, [basic.def.odr]/10 (WP-5852): a local class that a friend makes
// usable outside its discarded statement. What its member function names is
// not odr-used there, so nothing instantiates it: a variable template's
// specialization is an external declaration, like a static data member, and
// never storage that reads zero. A generic lambda's instantiation outside
// uses what it names.
//@ expect: ir
//@ std: c++20
int start(int);
struct K {
  int n;
  K(int);
};
struct D {
  int n;
  D();
};
template <int N> int plain = start(N);
template <int N> inline int inl = start(N);
template <int N> K object(N);
template <int N> D constructed;
template <int N> D array[2];
template <int N> thread_local int local = start(N);
template <class T, int N> T partial = 0;
template <int N> int partial<int, N> = start(N);
template <int N> struct X {
  static int m;
  template <class T> static int member;
};
template <int N> int X<N>::m = start(N);
template <int N> template <class T> int X<N>::member = start(N);
template <int N> constexpr int constant = N;
template <int N> int called = start(N);

template <int N> struct Tag {};
template <class T, int N> struct Leave {
  friend auto get(Tag<N>) { return T{}; }
};
auto get(Tag<0>);
auto get(Tag<1>);
inline int discarded() {
  if constexpr (false) {
    struct Q {
      int operator()(int i) {
        return plain<1> + inl<2> + object<3>.n + constructed<4>.n +
               array<5>[i].n + local<6> + partial<int, 7> + X<8>::m +
               X<9>::member<int> + constant<10>;
      }
    };
    Leave<Q, 0> q;
    using L = decltype([](auto i) -> int { return called<11> + i; });
    Leave<L, 1> l;
  }
  return 0;
}
int use() { return discarded() + get(Tag<0>())(1) + get(Tag<1>())(1); }
