//@ expect: run
//@ std: c++20
//@ stdout: 111 1
// WP-6004: static data members of a class template instance whose types their
// initializers give start in the order in which they are read, before a member
// with a written type that reads them: an `auto` one and one with a deduced
// class type.
extern "C" int printf(const char *, ...);
int e(int i) { return i; }
template <class T> struct W {
  T t;
  W(T x) : t(x) {}
};
template <class T> struct A {
  static inline auto x = e(1);
  static inline auto y = x + 10;
  static inline W z = W(y + 100);
  static inline int a[] = {z.t, y};
};
int u() { return A<int>::a[0]; }

// One with a deduced class type that only a declaration uses is started.
bool started;
struct E {
  E(int) { started = true; }
  ~E() {}
};
template <class U> struct M { static inline W v = W(U(1)); };
template <auto *> struct X {};
auto f() -> X<&M<E>::v>;

int main() { printf("%d %d\n", A<int>::a[0], started); }
