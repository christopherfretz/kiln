// clang folds an initializer list element by element where it emits the variable. One with a value at its declaration
// has no side effects, so an internal variable waits for its use, after the definition of `f`.
constexpr int f();
struct A { int n; };
struct C { int n; constexpr C(int x) : n(x) {} };
struct Two { int n, m; };
#define LATE (1.0 / 0.0 > 0 ? 4 : 0) + __builtin_constant_p(f())
static A list = {LATE};
static A named = A{LATE};
static int array[1] = {LATE};
static C objects[1] = {C(LATE)};
static int scalar = LATE;
static C object = LATE;
A external = {LATE};
static Two no_value = {f(), 1};
constexpr int f() { return 10; }
int main() {
  return list.n + named.n + array[0] + objects[0].n + scalar + object.n + external.n + no_value.n + no_value.m;
}
