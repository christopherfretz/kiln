// [dcl.fct.default]/4, [dcl.link]/6: an extern "C" function declared in
// several namespaces is one function, and the declarations of each
// namespace have default arguments of their own. What one of them adds
// after a using-declaration is not used through it: a call reads the
// declaration it finds. clang 22 and 19 and GCC 13, 14 and 16.1 agree on
// these programs (WP-5941). The cases on which they differ, and a call for
// which two scopes give a default argument: WP-6071.
//@ expect: run
//@ stdout: ok
extern "C" int printf(const char *, ...);
int failed;
void check(int line, int got, int want) {
  if (got != want)
    printf("line %d: got %d, want %d\n", line, got, want), ++failed;
}
#define CHECK(got, want) check(__LINE__, got, want)

// The namespace declares the function too; the other one's default
// argument is added after the using-declaration.
namespace p {
extern "C" int wp5941_after(int, int);
}
namespace r {
extern "C" int wp5941_after(int, int);
int wp5941_after(long) { return 2; }
using p::wp5941_after;
} // namespace r
namespace p {
extern "C" int wp5941_after(int, int = 6);
}

// It is there before two using-declarations.
namespace p1 {
extern "C" int wp5941_two(int, int);
}
namespace p2 {
extern "C" int wp5941_two(int, int = 6);
}
namespace n {
extern "C" int wp5941_two(int, int);
int wp5941_two(long) { return 2; }
using p2::wp5941_two;
using p1::wp5941_two;
} // namespace n

int main() {
  CHECK(r::wp5941_after(0), 2);
  CHECK(n::wp5941_two(0), 2);
  if (!failed)
    printf("ok\n");
  return failed != 0;
}
extern "C" int wp5941_after(int, int b) { return b; }
extern "C" int wp5941_two(int, int b) { return b; }
