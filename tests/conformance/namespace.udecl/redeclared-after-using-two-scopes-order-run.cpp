// [over.match.viable]/2.3, [dcl.fct.default]/4, [dcl.link]/6: the default
// arguments of an extern "C" function declared in two namespaces, where
// the answer must not depend on the order in which a lookup finds the two.
// GCC 13, 14 and 16.1 agree; clang 22 and 19 read the declaration they
// found last. `differ` and `spelled` are ill-formed: two scopes give a
// default argument that makes the function viable
// ([over.match.viable]/2.3; WP-6071). GCC rejects both; kiln takes the
// newest declaration's, in both orders (WP-5941).
//@ expect: run
//@ skip(clang): clang takes the default arguments of the declaration it found last
//@ skip(gcc): GCC rejects the two calls named above
//@ stdout: ok
extern "C" int printf(const char *, ...);
int failed;
void check(int line, int got, int want) {
  if (got != want)
    printf("line %d: got %d, want %d\n", line, got, want), ++failed;
}
#define CHECK(got, want) check(__LINE__, got, want)

namespace p {
struct T {};
extern "C" int wp5941_o(int, int = 7, int = 1);
template <class T> int wp5941_o(T) { return 3; }
extern "C" int wp5941_adl(T, int = 7);
extern "C" int wp5941_differ(int, int = 7);
extern "C" int wp5941_spelled(int, int = 3 + 4);
} // namespace p
namespace r {
struct U {};
extern "C" int wp5941_o(int, int, int);
extern "C" int wp5941_adl(p::T, int);
extern "C" int wp5941_differ(int, int = 6);
extern "C" int wp5941_spelled(int, int = 7);
} // namespace r

// Two using-declarations in one namespace: both orders, and one repeated.
namespace pr {
using p::wp5941_o;
using r::wp5941_o;
using p::wp5941_differ;
using r::wp5941_differ;
using p::wp5941_spelled;
using r::wp5941_spelled;
} // namespace pr
namespace rp {
using r::wp5941_o;
using p::wp5941_o;
using r::wp5941_differ;
using p::wp5941_differ;
using r::wp5941_spelled;
using p::wp5941_spelled;
} // namespace rp
namespace prp {
using p::wp5941_o;
using r::wp5941_o;
using p::wp5941_o;
using r::wp5941_o;
} // namespace prp

// The default argument is added after both using-declarations.
namespace p {
extern "C" int wp5941_n(int, int);
}
namespace r {
extern "C" int wp5941_n(int, int);
}
namespace pr {
using p::wp5941_n;
using r::wp5941_n;
} // namespace pr
namespace rp {
using r::wp5941_n;
using p::wp5941_n;
} // namespace rp
namespace p {
extern "C" int wp5941_n(int, int = 7);
}

// At block scope.
int block_pr() {
  using p::wp5941_o;
  using r::wp5941_o;
  return wp5941_o(0);
}
int block_rp() {
  using r::wp5941_o;
  using p::wp5941_o;
  return wp5941_o(0);
}

// A dependent call, a constraint.
template <class T> int dep_pr(T t) { return pr::wp5941_o(t); }
template <class T> int dep_rp(T t) { return rp::wp5941_o(t); }
template <class T> concept Pr = requires(T t) { pr::wp5941_o(t, 0); };
template <class T> concept Rp = requires(T t) { rp::wp5941_o(t, 0); };
static_assert(Pr<int> && Rp<int>);

// Three using-declarations; the scope in the middle got its default
// arguments in two steps.
namespace s1 {
extern "C" int wp5941_h(int, int, int);
}
namespace s2 {
extern "C" int wp5941_h(int, int, int = 1);
extern "C" int wp5941_h(int, int = 70, int);
} // namespace s2
namespace s3 {
extern "C" int wp5941_h(int, int, int = 9);
}
namespace s123 {
using s1::wp5941_h;
using s2::wp5941_h;
using s3::wp5941_h;
} // namespace s123
namespace s231 {
using s2::wp5941_h;
using s3::wp5941_h;
using s1::wp5941_h;
} // namespace s231
namespace s312 {
using s3::wp5941_h;
using s1::wp5941_h;
using s2::wp5941_h;
} // namespace s312

// Argument-dependent lookup in two associated namespaces, and beside
// ordinary lookup.
template <class A, class B> struct Two {
  operator p::T() const { return {}; }
};
int ordinary_and_adl() {
  using r::wp5941_adl;
  return wp5941_adl(p::T{});
}

int main() {
  CHECK(pr::wp5941_o(0), 71);
  CHECK(rp::wp5941_o(0), 71);
  CHECK(prp::wp5941_o(0), 71);
  CHECK(pr::wp5941_n(0), 7);
  CHECK(rp::wp5941_n(0), 7);
  CHECK(block_pr(), 71);
  CHECK(block_rp(), 71);
  CHECK(dep_pr(0), 71);
  CHECK(dep_rp(0), 71);
  CHECK(s123::wp5941_h(0), 71);
  CHECK(s231::wp5941_h(0), 71);
  CHECK(s312::wp5941_h(0), 71);
  CHECK(ordinary_and_adl(), 7);
  CHECK(wp5941_adl(Two<p::T, r::U>{}), 7);
  CHECK(wp5941_adl(Two<r::U, p::T>{}), 7);
  CHECK(pr::wp5941_differ(0), 6);
  CHECK(rp::wp5941_differ(0), 6);
  CHECK(pr::wp5941_spelled(0), 7);
  CHECK(rp::wp5941_spelled(0), 7);
  if (!failed)
    printf("ok\n");
  return failed != 0;
}
extern "C" int wp5941_o(int, int b, int c) { return b * 10 + c; }
extern "C" int wp5941_n(int, int b) { return b; }
extern "C" int wp5941_h(int a, int b, int c) { return a + b + c; }
extern "C" int wp5941_adl(p::T, int b) { return b; }
extern "C" int wp5941_differ(int, int b) { return b; }
extern "C" int wp5941_spelled(int, int b) { return b; }
