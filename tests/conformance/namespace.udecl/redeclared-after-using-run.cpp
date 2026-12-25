// [namespace.udecl]/9 note 4, [over.match.viable]/2.3,
// [dcl.fct.default]/4: a using-declaration names the entity, so a default
// argument that a redeclaration in the function's own scope adds later is
// used by every call after it, whatever using-declaration found the
// function. The same for what else a redeclaration adds: an array bound
// ([dcl.array]/8) and a stricter alignment ([dcl.align]/6). clang 22 and
// 19 read the declaration the using-declaration named, here `f(long)` and
// an incomplete type. GCC 13, 14 and 16.1 agree with the text. Forms all
// of them agree on: redeclared-after-using-agreed-run.cpp (WP-5941).
//@ expect: run
//@ skip(clang): clang does not see what a redeclaration adds after the using-declaration
//@ stdout: ok
extern "C" int printf(const char *, ...);
int failed;
void check(int line, int got, int want) {
  if (got != want)
    printf("line %d: got %d, want %d\n", line, got, want), ++failed;
}
#define CHECK(got, want) check(__LINE__, got, want)

namespace p {
int f(int, int);
int f(long);
int one(int, int);
int tail(int, int, int = 7);
extern int x[];
extern int al;
template <class U, class V> int t(U);
int t(...);
int wk(int);
} // namespace p
namespace q {
using p::f;
using p::one;
using p::tail;
using p::x;
using p::al;
using p::t;
using p::wk;
inline namespace v {
using p::f; // two using-declarations of one function
}
} // namespace q
namespace r {
using q::f; // names what the using-declaration in q names
}
namespace p {
int f(int, int = 5);
int one(int, int = 5);
int tail(int, int = 5, int);
extern int x[3];
alignas(16) extern int al;
template <class U, class V = int> int t(U);
__attribute__((weak)) int wk(int);
} // namespace p

template <class T> int size_known(T (&)[3]) { return 1; }
template <class T> int size_known(T &) { return 2; }

void namespace_scope() {
  CHECK(q::f(0), 5);
  CHECK(q::v::f(0), 5);
  CHECK(r::f(0), 5);
  CHECK(q::one(0), 5);
  CHECK(q::tail(0), 57);
  CHECK(sizeof(q::x) / sizeof(int), 3);
  CHECK(size_known(q::x), 1);
  int sum = 0;
  for (int i : q::x)
    sum += i;
  CHECK(sum, 7);
  CHECK(__alignof__(q::al), 16);
  CHECK(q::t(0), 1);
  CHECK(q::wk ? 1 : 2, 2);
}

void block_scope() {
  using q::f;
  CHECK(f(0), 5);
  using namespace r;
  CHECK(r::f(0), 5);
}

template <class T> int dependent(T t) { return q::f(t); }

// The definition adds the default argument.
namespace p {
int g(int, int);
int g(long);
} // namespace p
using p::g;
namespace p {
int g(int, int b = 5) { return b; }
int g(long) { return 2; }
} // namespace p

// Class members ([namespace.udecl]/1, /14).
struct B {
  int m(int, int);
  int m(long);
  static int s(int, int);
  static int s(long);
  static int a[];
};
struct D : B {
  using B::m;
  using B::s;
  using B::a;
  int early() { return m(0) * 10 + s(0); } // before the redeclarations
  int late();
};
int B::m(int, int b = 5) { return b; }
int B::m(long) { return 2; }
int B::s(int, int b = 5) { return b; }
int B::s(long) { return 2; }
int B::a[3];
int D::late() { return m(0) * 10 + this->s(0); }
struct E : D {
  using D::m;
};

// One extern "C" function, all of it in the namespace the
// using-declaration named.
namespace c1 {
extern "C" int wp5941_c(int, int);
}
namespace c2 {
using c1::wp5941_c;
int wp5941_c(long) { return 2; }
} // namespace c2
namespace c1 {
extern "C" int wp5941_c(int, int = 5);
extern "C" int wp5941_c(int, int b) { return b; }
} // namespace c1

// A friend declaration between or after does not hide the redeclaration.
namespace p {
int h(int, int);
int h(long);
struct S {
  friend int h(int, int);
};
} // namespace p
namespace q {
using p::h;
}
namespace p {
int h(int, int = 5);
struct U {
  friend int h(int, int);
};
int h(int, int b) { return b; }
int h(long) { return 2; }
} // namespace p

int main() {
  namespace_scope();
  block_scope();
  CHECK(dependent(0), 5);
  CHECK(::g(0), 5);
  CHECK(D().m(0), 5);
  CHECK(D().early(), 22);
  CHECK(D().late(), 55);
  CHECK(D::s(0), 5);
  CHECK(sizeof(D::a) / sizeof(int), 3);
  CHECK(E().m(0), 5);
  CHECK(c2::wp5941_c(0), 5);
  CHECK(q::h(0), 5);
  if (!failed)
    printf("ok\n");
  return failed != 0;
}

namespace p {
int f(int, int b) { return b; }
int f(long) { return 2; }
int one(int, int b) { return b; }
int tail(int, int b, int c) { return b * 10 + c; }
int x[3] = {1, 2, 4};
alignas(16) int al;
template <class U, class V> int t(U) { return 1; }
int t(...) { return 2; }
} // namespace p
