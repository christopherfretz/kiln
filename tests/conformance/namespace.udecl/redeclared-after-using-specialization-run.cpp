// An explicit specialization of a class template's member does not repeat the
// template's default argument, and cannot ([temp.expl.spec]/19): a call
// through a using-declaration older than the specialization keeps the
// template's, as a direct call does. So also where a friend declaration
// follows (WP-5941). clang 22 and 19 and GCC agree.
//@ expect: run
//@ stdout: ok
extern "C" int printf(const char *, ...);

template <class T> struct G {
  int v;
  G() : v(0) {}
  G(T, T, int b = 5) : v(b) {}
  int m(int, int = 5) { return 1; }
  static int s(int, int = 5) { return 1; }
  template <class U> int t(U, int = 5) { return 1; }
  int twice(int, int = 5) { return 1; }
  int dflt(int, int = 5) { return 1; }
};
struct H : G<int> {
  using G<int>::G;
  using G<int>::m;
  using G<int>::s;
  using G<int>::t;
  using G<int>::twice;
  using G<int>::dflt;
};
struct HH : H {
  using H::m;
  using H::s;
};

template <> int G<int>::m(int, int b) { return b; }
template <> int G<int>::s(int, int b) { return b; }
template <> template <> int G<int>::t(int, int b) { return b; }
template <> G<int>::G(int, int, int b) : v(b + 1) {}
// Declared, then defined.
template <> int G<int>::twice(int, int);
template <> int G<int>::twice(int, int b) { return b + 2; }

// A friend declaration after the using-declaration.
namespace p {
int f(int, int = 5);
int f(long);
} // namespace p
namespace q {
using p::f;
}
namespace p {
struct S {
  friend int f(int, int);
};
} // namespace p

int failed = 0;
void check(int line, int got, int want) {
  if (got != want)
    printf("line %d: %d, not %d\n", line, got, want), failed = 1;
}
int main() {
  check(__LINE__, G<int>().m(0), 5);
  check(__LINE__, H().m(0), 5);
  check(__LINE__, HH().m(0), 5);
  check(__LINE__, G<int>::s(0), 5);
  check(__LINE__, H::s(0), 5);
  check(__LINE__, HH::s(0), 5);
  check(__LINE__, G<int>().t(0), 5);
  check(__LINE__, H().t(0), 5);
  check(__LINE__, G<int>(0, 0).v, 6);
  check(__LINE__, H(0, 0).v, 6);
  check(__LINE__, G<int>().twice(0), 7);
  check(__LINE__, H().twice(0), 7);
  check(__LINE__, H().dflt(0), 1);
  check(__LINE__, q::f(0), 5);
  if (!failed)
    printf("ok\n");
  return failed;
}
namespace p {
int f(int, int b) { return b; }
int f(long) { return 2; }
} // namespace p
