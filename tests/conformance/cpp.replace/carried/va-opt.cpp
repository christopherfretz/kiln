// [cpp.subst]/3: `__VA_OPT__` taken, taken with an empty parameter
// (`empty`), not taken (`dropped`); the GNU `, ## __VA_ARGS__` comma kept,
// or removed with an omitted variadic argument (`dropped`)
// (spec/pp.md "Carried fates", KM-4).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: va-opt.record
#define E
#define V(a, ...) a __VA_OPT__(+ __VA_ARGS__)
#define W(a, ...) (0 __VA_OPT__(+ a + 1))
#define G(a, ...) g(a, ##__VA_ARGS__)
int g(int, ...);
int v1 = V(1, 2);
int v2 = V(1);
int v3 = V(1, E);
int w1 = W(, x);
int w2 = W(2, x);
int w3 = W(2);
int g1 = G(1);
int g2 = G(1, 2);
