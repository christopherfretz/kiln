// [dcl.fct.default]/4, [namespace.def.general]/7: a function of an inline
// namespace defined through the enclosing namespace keeps the default
// arguments written in the inline namespace: they belong to the scope the
// function is a member of, not to the one its definition's qualifier names.
// Found directly and through a using-declaration in another namespace, at
// global scope, or in the enclosing namespace of the inline one. clang 22
// and 19 and GCC 13, 14 and 16.1 agree. The invalid twin:
// redeclared-after-using-inline-namespace-errors.cpp (WP-5941).
//@ expect: run
//@ stdout: ok
extern "C" int printf(const char *, ...);
int failed;
void check(int line, int got, int want) {
  if (got != want)
    printf("line %d: got %d, want %d\n", line, got, want), ++failed;
}
#define CHECK(got, want) check(__LINE__, got, want)

namespace q {
inline namespace v {
int one(int, int = 5);
int two(int, int = 5);
int two(long);
int split(int, int, int = 7);
struct T {};
int adl(T, int = 5);
template <class... A> int adl(T, A...) { return 2; }
extern "C" int wp5941_inl(int, int = 5);
int local(int, int = 5);
} // namespace v
} // namespace q
namespace r {
using q::one;
using q::two;
using q::wp5941_inl;
} // namespace r
using q::adl;
using q::one;
using q::two;

int q::one(int, int b) { return b; }
int q::two(int, int b) { return b; }
int q::two(long) { return 2; }
int q::split(int a, int b = 6, int c) { return a + b + c; }
int q::adl(T, int b) { return b; }
int q::wp5941_inl(int, int b) { return b; }
// The definition names the inline namespace itself.
int q::v::local(int, int b) { return b; }

// Two levels of inline namespace, defined through either.
namespace n {
inline namespace v {
inline namespace w {
int outer(int, int = 5);
int outer(long);
int inner(int, int = 5);
int inner(long);
} // namespace w
} // namespace v
} // namespace n
namespace r {
using n::inner;
using n::outer;
} // namespace r
int n::outer(int, int b) { return b; }
int n::outer(long) { return 2; }
int n::v::inner(int, int b) { return b; }
int n::v::inner(long) { return 2; }

int main() {
  CHECK(q::one(0), 5);
  CHECK(q::v::one(0), 5);
  CHECK(r::one(0), 5);
  CHECK(::one(0), 5);
  CHECK(q::two(0), 5);
  CHECK(r::two(0), 5);
  CHECK(::two(0), 5);
  CHECK(q::split(1), 14);
  CHECK(adl(q::T{}), 5);
  CHECK(q::adl(q::T{}), 5);
  CHECK(q::wp5941_inl(0), 5);
  CHECK(r::wp5941_inl(0), 5);
  CHECK(q::local(0), 5);
  CHECK(n::outer(0), 5);
  CHECK(n::inner(0), 5);
  CHECK(r::outer(0), 5);
  CHECK(r::inner(0), 5);
  if (!failed)
    printf("ok\n");
  return failed != 0;
}
