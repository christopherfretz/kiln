// [stmt.if]/2 (WP-5852, WP-5982): what a member function of a local class in a
// discarded statement names is started where it is named, so before a variable
// that a default argument or default member initializer used beside it names,
// if both are used later. 14 forms of that default use, each followed by a
// local class. Order of the two variables of each form, 1 = the default use's:
// clang 22: 1 2; kiln before WP-5852: 1 2; kiln: 2 1. The standard leaves the
// order open ([basic.start.dynamic]/1); clang 19 has 1 2 too, and so has kiln
// at level 19.
//@ expect: run
//@ std: c++17
//@ min-oracle: 22
//@ xfail(kiln): WP-5982, a local class's member function in a discarded statement starts what it names
extern "C" int printf(const char *, ...);
int order[40], n;
int start(int i) { return order[n++] = i; }
template <int N> struct Id {};
template <class T> struct X;
template <int N> struct X<Id<N>> { static int m; };
template <int N> int X<Id<N>>::m = start(N);
template <class T> int g() { return X<T>::m; }
struct Any {
  int *p;
  template <class T> Any(T) : p(&X<T>::m) {}
};
template <class T> int gd(T, int = g<T>()) { return 0; }
template <class T> struct A { Any any = T(); int z; };
template <class T> struct B { Any any = T(); int z; B() = default; };
template <class T> struct G { Any any = T(); };
template <class T> struct MA { A<T> a; };
template <class T> struct MB { B<T> b; };
template <class T> struct MBd { B<T> b; MBd() = default; };
template <class T> struct DB : B<T> {};
template <class T> struct DBd : B<T> { DBd() = default; };
template <class T> struct NG { G<T> g{}; };
template <class T> int hh(T, int = gd(T())) { return 0; }

inline void discarded1() {
  if constexpr (false) {
    A<Id<1>> v;
    struct R { int f() { return g<Id<2>>(); } };
  }
}
inline void discarded2() {
  if constexpr (false) {
    B<Id<3>> v;
    struct R { int f() { return g<Id<4>>(); } };
  }
}
inline void discarded3() {
  if constexpr (false) {
    MB<Id<5>> v;
    struct R { int f() { return g<Id<6>>(); } };
  }
}
inline void discarded4() {
  if constexpr (false) {
    MBd<Id<7>> v;
    struct R { int f() { return g<Id<8>>(); } };
  }
}
inline void discarded5() {
  if constexpr (false) {
    DB<Id<9>> v;
    struct R { int f() { return g<Id<10>>(); } };
  }
}
inline void discarded6() {
  if constexpr (false) {
    DBd<Id<11>> v;
    struct R { int f() { return g<Id<12>>(); } };
  }
}
inline void discarded7() {
  if constexpr (false) {
    MA<Id<13>> v;
    struct R { int f() { return g<Id<14>>(); } };
  }
}
inline void discarded8() {
  if constexpr (false) {
    G<Id<15>> v{};
    struct R { int f() { return g<Id<16>>(); } };
  }
}
inline void discarded9() {
  if constexpr (false) {
    NG<Id<17>> v{};
    struct R { int f() { return g<Id<18>>(); } };
  }
}
inline void discarded10() {
  if constexpr (false) {
    (void)B<Id<19>>();
    struct R { int f() { return g<Id<20>>(); } };
  }
}
inline void discarded11() {
  if constexpr (false) {
    (void)new B<Id<21> >;
    struct R { int f() { return g<Id<22>>(); } };
  }
}
inline void discarded12() {
  if constexpr (false) {
    gd(Id<23>());
    struct R { int f() { return g<Id<24>>(); } };
  }
}
inline void discarded13() {
  if constexpr (false) {
    hh(Id<25>());
    struct R { int f() { return g<Id<26>>(); } };
  }
}
inline void discarded14() {
  if constexpr (false) {
    struct Q { int f() { return gd(Id<27>()); } };
    struct R { int f() { return g<Id<28>>(); } };
  }
}
void later1() {
  A<Id<1>> v;
  struct R { int f() { return g<Id<2>>(); } };
}
void later2() {
  B<Id<3>> v;
  struct R { int f() { return g<Id<4>>(); } };
}
void later3() {
  MB<Id<5>> v;
  struct R { int f() { return g<Id<6>>(); } };
}
void later4() {
  MBd<Id<7>> v;
  struct R { int f() { return g<Id<8>>(); } };
}
void later5() {
  DB<Id<9>> v;
  struct R { int f() { return g<Id<10>>(); } };
}
void later6() {
  DBd<Id<11>> v;
  struct R { int f() { return g<Id<12>>(); } };
}
void later7() {
  MA<Id<13>> v;
  struct R { int f() { return g<Id<14>>(); } };
}
void later8() {
  G<Id<15>> v{};
  struct R { int f() { return g<Id<16>>(); } };
}
void later9() {
  NG<Id<17>> v{};
  struct R { int f() { return g<Id<18>>(); } };
}
void later10() {
  (void)B<Id<19>>();
  struct R { int f() { return g<Id<20>>(); } };
}
void later11() {
  (void)new B<Id<21> >;
  struct R { int f() { return g<Id<22>>(); } };
}
void later12() {
  gd(Id<23>());
  struct R { int f() { return g<Id<24>>(); } };
}
void later13() {
  hh(Id<25>());
  struct R { int f() { return g<Id<26>>(); } };
}
void later14() {
  struct Q { int f() { return gd(Id<27>()); } };
  struct R { int f() { return g<Id<28>>(); } };
}

int main() {
  int at[29] = {}, bad = 0;
  for (int i = 0; i < n; ++i) at[order[i]] = i + 1;
  for (int k = 1; k <= 14; ++k)
    if (!at[2 * k - 1] || at[2 * k - 1] > at[2 * k]) {
      printf("%d: at %d and %d\n", k, at[2 * k - 1], at[2 * k]);
      bad = 1;
    }
  return bad;
}
