// [namespace.udecl]/9 note 4, [dcl.fct.default]/4: forms on which the
// text, clang 22/19 and GCC 13/14/16.1 agree. Found directly and through
// a using-declaration that is older than the redeclaration, the name
// denotes the entity with what the redeclaration added. What must stay
// unseen: a redeclaration after the call, a default argument given in
// another scope (a block's, or another namespace's declaration of an
// extern "C" function), an overload added later. An inherited constructor
// keeps the parameters it had. The forms where clang differs:
// redeclared-after-using-run.cpp (WP-5941).
//@ expect: run
//@ stdout: ok
extern "C" int printf(const char *, ...);
int failed;
void check(int line, int got, int want) {
  if (got != want)
    printf("line %d: got %d, want %d\n", line, got, want), ++failed;
}
#define CHECK(got, want) check(__LINE__, got, want)

// Both routes: the inline namespace and the using-declaration.
namespace q {
inline namespace v {
int f(int, int);
int f(long);
int one(int, int);
extern int x[];
extern int al;
template <class T, class U> int t(T);
int t(...);
template <class T, class U> struct X;
auto deduced();
constexpr int value();
extern const int n;
} // namespace v
using v::f;
using v::one;
using v::x;
using v::al;
using v::t;
using v::X;
using v::deduced;
using v::value;
using v::n;
inline namespace v {
int f(int, int = 5);
int one(int, int = 5);
extern int x[3];
alignas(16) extern int al;
template <class T, class U = int> int t(T) { return 1; }
int t(...) { return 2; }
template <class T, class U = int> struct X {
  int m = 1;
};
auto deduced() { return 3; }
constexpr int value() { return 3; }
constexpr int n = 3;
} // namespace v
int both() { return f(0); }
} // namespace q
template <int N> struct K {
  static constexpr int v = N;
};

void both_routes() {
  CHECK(q::both(), 5);
  CHECK(q::f(0), 5);
  CHECK(q::one(0), 5);
  CHECK(sizeof(q::x), 3 * sizeof(int));
  CHECK(__alignof__(q::al), 16);
  CHECK(q::t(0), 1);
  CHECK(q::X<int>().m, 1);
  CHECK(q::deduced(), 3);
  CHECK(K<q::value()>::v, 3);
  CHECK(K<q::n>::v, 3);
}
namespace q {
inline namespace v {
int f(int, int b) { return b; }
int f(long) { return 2; }
int one(int, int b) { return b; }
int x[3];
alignas(16) int al;
} // namespace v
} // namespace q

// A redeclaration after the call.
namespace p {
int f(int, int);
int f(long);
} // namespace p
namespace w {
using p::f;
int before() { return f(0); }
} // namespace w
template <class T> int not_dependent(T) { return w::f(0); }
int block_before() {
  using p::f;
  return f(0);
}
namespace p {
int f(int, int = 5);
int f(int) = delete; // added later: not named by w's using-declaration
} // namespace p

// A block-scope redeclaration has default arguments of its own.
namespace b {
int f(int, int);
int f(long);
} // namespace b
namespace bu {
using b::f;
}
namespace b {
int own() {
  int f(int, int = 9);
  return f(0);
}
} // namespace b
int after_block() { return bu::f(0); }
namespace b {
int f(int, int b) { return b; }
int f(long) { return 2; }
} // namespace b

// Another namespace's declaration of the same extern "C" function.
namespace c1 {
extern "C" int wp5941_d(int, int);
}
namespace c2 {
using c1::wp5941_d;
int wp5941_d(long) { return 2; }
} // namespace c2
namespace c3 {
extern "C" int wp5941_d(int, int = 5);
}
extern "C" int wp5941_d(int, int b) { return b; }

// Inherited constructors.
struct B {
  int v;
  B(int, int, int);
  B(long);
};
struct D : B {
  using B::B;
};
B::B(int, int b = 5, int = 6) : v(b) {}
B::B(long) : v(2) {}

// Default arguments of a template are all given at once.
namespace p {
template <class T> int tf(T, int = 5);
}
namespace w {
using p::tf;
}
namespace p {
template <class T> int tf(T, int b) { return b; }
} // namespace p

// An explicit specialization of a member keeps the template's default
// argument, found through a using-declaration that is older.
template <class T> struct G {
  int m(int, int = 5) { return 1; }
  static int a[];
};
struct H : G<int> {
  using G<int>::m;
};
template <> int G<int>::m(int, int b) { return b; }

int main() {
  both_routes();
  CHECK(w::before(), 2);
  CHECK(not_dependent(0), 2);
  CHECK(block_before(), 2);
  CHECK(b::own(), 9);
  CHECK(after_block(), 2);
  CHECK(c2::wp5941_d(0), 2);
  CHECK(D(0).v, 2);
  CHECK(w::tf(0), 5);
  CHECK(H().m(0), 5);
  int (*pf)(int, int) = w::f;
  CHECK(pf(0, 4), 4);
  if (!failed)
    printf("ok\n");
  return failed != 0;
}
namespace p {
int f(int, int b) { return b; }
int f(long) { return 2; }
} // namespace p
