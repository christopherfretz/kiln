// A function version that is no candidate (x86 multiversioning: only the
// `default` version is) found by argument-dependent lookup does not mark the
// candidate before it: `1 == a` below selects the reversed form of the
// operator ordinary lookup found, and its row has that route, not an
// incomplete `adl` one (spec/ast.md §18.16.4, WP-5610).
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu
//@ written-refs: multiversion-skipped-version-routes.refs
namespace n {
struct M {};
__attribute__((target("avx2"))) bool operator==(M, char*);
__attribute__((target("default"))) bool operator==(M, char*);
__attribute__((target("avx2"))) int f(M, char*);
__attribute__((target("default"))) int f(M, char*);
}
bool operator==(const n::M&, long);
int f(n::M, int);
bool k1 = 1 == n::M{};
bool k2 = n::M{} == 1;
int k3 = f(n::M{}, 1);
