// [module.interface]/5: an exported using-declaration shall not name an entity
// with module linkage, and a friend declaration in an exported class does not
// export the function or class it names (WP-6408).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 21:17 error "using declaration referring to 'g' with module linkage cannot be exported"
//@ diag: 16:5 note "target of using declaration"
//@ diag: 22:17 error "using declaration referring to 'S' with module linkage cannot be exported"
//@ diag: 17:8 note "target of using declaration"
//@ skip(clang): clang 19 and 22 accept both; the importers find the function and the class
//@ args: -x c++-module
export module m;
namespace n {
export struct E { friend int g(E); friend struct S; friend int h(E); };
int g(E) { return 1; }
struct S {};
export int h(E);
export int k(E);
}
export using n::g;
export using n::S;
export using n::h;
