// [basic.lookup.argdep] with x86 function multiversioning: a version that is
// no candidate, found by argument-dependent lookup, does not mark the
// function ordinary lookup found, called here, as found that way (WP-5610).
//@ expect: ast
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu
//@ ast-filter: test
namespace n {
struct M {};
__attribute__((target("avx2"))) int f(const M&, char*);
__attribute__((target("default"))) int f(const M&, char*);
}
int f(const n::M&, int);
int test_call(const n::M& m) { return f(m, 1); }
