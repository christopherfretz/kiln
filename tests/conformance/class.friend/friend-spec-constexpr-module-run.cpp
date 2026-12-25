// [temp.friend]/1.3, [dcl.constexpr]/1, [module.reach]/2: a friend that
// names a function template specialization and leaves out its `constexpr`
// or `consteval`, from a module: the specializations are still constexpr
// or immediate in the importer. Under `--bmi-image` the module falls back
// to replaying its source ("a friend specialization or member of a class
// template"). WP-5928.
//@ skip(clang): clang 19/22 take the friend's specifier, so the specialization is no longer constexpr
//@ args: -std=c++23
//@ expect: run
//@ module: fsc=Inputs/friend-spec-constexpr.cppm
//@ stdout: 5 7 6
import fsc;
extern "C" int printf(const char *, ...);
constexpr M<int> m{5};
constexpr M<long> l{7};
constexpr M<int *> p{6};
static_assert(from_module == 7);
static_assert(data(m) == 5 && now(m) == 5 && f(5) == 5 && after(5) == 6);
static_assert(data(l) == 7 && now(l) == 7 && f(5L) == 5 && after(5L) == 5);
static_assert(pdata(p) == 6 && B(5L).v == 5 && B{}.deduced(5) == 5);
int arr[data(l)];
int main() { printf("%d %d %d\n", data(m), int(sizeof arr / sizeof(int)), pdata(p)); }
