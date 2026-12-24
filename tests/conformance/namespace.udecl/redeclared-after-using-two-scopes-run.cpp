// [over.match.viable]/2.3, [dcl.fct.default]/4, [dcl.link]/6: the
// declarations of an extern "C" function in two namespaces name one
// function, and each namespace's have default arguments of their own. A
// lookup that finds both uses the ones of either: here only one scope has
// them, or both have the same number of them. clang 22 and 19 and GCC 13,
// 14 and 16.1 agree. The orders on which clang differs:
// redeclared-after-using-two-scopes-order-run.cpp (WP-5941).
//@ expect: run
//@ stdout: ok
extern "C" int printf(const char *, ...);
int failed;
void check(int line, int got, int want) {
  if (got != want)
    printf("line %d: got %d, want %d\n", line, got, want), ++failed;
}
#define CHECK(got, want) check(__LINE__, got, want)

// A direct declaration and a using-declaration of the other one.
extern "C" int wp5941_a(int, int = 6);
namespace p {
extern "C" int wp5941_a(int, int);
}
using p::wp5941_a;

// The default argument is added after the using-declaration.
namespace p {
extern "C" int wp5941_b(int, int);
}
namespace r {
extern "C" int wp5941_b(int, int);
int wp5941_b(long) { return 2; }
using p::wp5941_b;
} // namespace r
namespace r {
extern "C" int wp5941_b(int, int = 7);
}

// Two using-directives, in both orders.
namespace d1 {
extern "C" int wp5941_c(int, int = 7);
extern "C" int wp5941_d(int, int);
} // namespace d1
namespace d2 {
extern "C" int wp5941_c(int, int);
extern "C" int wp5941_d(int, int = 7);
} // namespace d2
namespace u12 {
using namespace d1;
using namespace d2;
int c() { return wp5941_c(0); }
int d() { return wp5941_d(0); }
} // namespace u12
namespace u21 {
using namespace d2;
using namespace d1;
int c() { return wp5941_c(0); }
int d() { return wp5941_d(0); }
} // namespace u21

// Three scopes, one of which gets its default arguments in two steps: its
// newest declaration holds both.
namespace s1 {
extern "C" int wp5941_e(int, int, int);
}
namespace s2 {
extern "C" int wp5941_e(int, int, int = 1);
}
namespace s3 {
extern "C" int wp5941_e(int, int, int = 9);
}
namespace s2 {
extern "C" int wp5941_e(int, int = 70, int);
}
namespace u3 {
using namespace s1;
using namespace s2;
using namespace s3;
int e() { return wp5941_e(0); }
} // namespace u3
namespace u3r {
using namespace s3;
using namespace s2;
using namespace s1;
int e() { return wp5941_e(0); }
} // namespace u3r

// Both scopes give the default argument that makes the function viable:
// ill-formed by [over.match.viable]/2.3, accepted by all of them when
// the two are written alike (docs/status/deviations.md).
namespace t1 {
extern "C" int wp5941_s(int, int = 7);
}
namespace t2 {
extern "C" int wp5941_s(int, int = 7);
}
namespace t12 {
using t1::wp5941_s;
using t2::wp5941_s;
} // namespace t12
namespace t21 {
using t2::wp5941_s;
using t1::wp5941_s;
} // namespace t21

// The function template beside it goes another way: its default arguments
// are never split between scopes.
namespace w1 {
extern "C" int wp5941_w(int, int);
template <class T> int wp5941_w(T, char * = nullptr) { return 3; }
} // namespace w1
namespace w2 {
extern "C" int wp5941_w(int, int = 7);
}
namespace w {
using namespace w1;
using namespace w2;
int f() { return wp5941_w(0); }
int t() { return wp5941_w(0L); }
} // namespace w

int main() {
  CHECK(wp5941_a(0), 6);
  CHECK(r::wp5941_b(0), 7);
  CHECK(u12::c(), 7);
  CHECK(u12::d(), 7);
  CHECK(u21::c(), 7);
  CHECK(u21::d(), 7);
  CHECK(u3::e(), 71);
  CHECK(u3r::e(), 71);
  CHECK(t12::wp5941_s(0), 7);
  CHECK(t21::wp5941_s(0), 7);
  CHECK(w::f(), 7);
  CHECK(w::t(), 3);
  // A passed argument needs none.
  CHECK(r::wp5941_b(0, 4), 4);
  // Not a call: the function is one, whatever its default arguments.
  int (*p12)(int, int) = t12::wp5941_s;
  int (*p21)(int, int) = &t21::wp5941_s;
  CHECK(p12 == p21, 1);
  if (!failed)
    printf("ok\n");
  return failed != 0;
}
extern "C" int wp5941_a(int, int b) { return b; }
extern "C" int wp5941_b(int, int b) { return b; }
extern "C" int wp5941_c(int, int b) { return b; }
extern "C" int wp5941_d(int, int b) { return b; }
extern "C" int wp5941_e(int a, int b, int c) { return a + b + c; }
extern "C" int wp5941_s(int, int b) { return b; }
extern "C" int wp5941_w(int, int b) { return b; }
