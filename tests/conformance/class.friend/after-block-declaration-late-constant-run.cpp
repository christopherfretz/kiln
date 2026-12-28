// [expr.const]/10.4, [temp.inst]/4: a constant expression may call a function
// that is defined before the evaluation, also through the block-scope
// declaration of an earlier instantiated body. `Holder<int>` instantiates the
// friend, which defines `ready`, before `run(1)` and `run(7)` are evaluated.
// GCC 13, 14 and 16.1 agree (docs/status/deviations.md). The same call at run
// time, on which clang agrees too: after-block-declaration-late-call-run.cpp.
// WP-6014.
//@ skip(clang): clang 19 and 22 report "undefined function 'ready' cannot be used in a constant expression"
//@ expect: run
//@ stdout: 50
extern "C" int printf(const char *, ...);
struct Token {};
template <class U> constexpr auto run(U) { constexpr int ready(Token); return ready(Token{}); }
constexpr int size = sizeof(run(1));
template <class T> struct Holder { friend constexpr int ready(Token) { return 50; } };
Holder<int> holder;
constexpr int value = run(1);
static_assert(run(7) == 50);
int main() {
  printf("%d\n", value);
}
