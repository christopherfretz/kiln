// Argument-dependent lookup sees a default argument that a redeclaration adds
// after a using-declaration of the function, whichever route finds it first
// ([namespace.udecl]/9 note 4, [over.match.viable]/2.3, WP-5941). GCC 13, 14
// and 16.1 do too; clang 22 and 19 keep the declaration the
// using-declaration named (docs/status/deviations.md).
//@ expect: run
//@ skip(clang): clang calls the variadic templates
//@ stdout: ok
extern "C" int printf(const char *, ...);

// The using-declaration at global scope, the namespace associated.
namespace p {
struct T {};
int g(T, int);
template <class... A> int g(T, A...) { return 2; }
} // namespace p
using p::g;
namespace p {
int g(T, int = 5);
}

// The using-declaration in the associated namespace.
namespace r {
struct U {};
int f(U, int);
template <class... A> int f(U, A...) { return 2; }
} // namespace r
namespace s {
struct V : r::U {};
struct W {
  operator r::U() const { return {}; }
};
using r::f;
} // namespace s
namespace r {
int f(U, int = 5);
}

// A hidden friend with its own default argument stays as it is.
namespace h {
struct X {
  friend int k(X, int b = 7) { return b; }
};
} // namespace h

int failed = 0;
void check(int line, int got, int want) {
  if (got != want)
    printf("line %d: %d, not %d\n", line, got, want), failed = 1;
}
int main() {
  check(__LINE__, g(p::T{}), 5);
  check(__LINE__, (g)(p::T{}), 5);
  check(__LINE__, f(s::V{}), 5);
  check(__LINE__, f(s::W{}), 5);
  check(__LINE__, k(h::X{}), 7);
  if (!failed)
    printf("ok\n");
  return failed;
}
namespace p {
int g(T, int b) { return b; }
}
namespace r {
int f(U, int b) { return b; }
}
