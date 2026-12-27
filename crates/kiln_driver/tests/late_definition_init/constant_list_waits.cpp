// Both lists are constant initializers, 0 at the declaration. clang folds them again where it emits the variable:
// `internal` waits for its use, after the definition of `f`.
constexpr int f();
struct A { int n; };
static A internal = {__builtin_constant_p(f())};
A external = {__builtin_constant_p(f())};
constexpr int f() { return 10; }
int main() { return internal.n * 10 + external.n + 1; }
