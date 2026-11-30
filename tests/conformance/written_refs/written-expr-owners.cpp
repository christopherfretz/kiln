// Written-reference rows for the expressions owned by declarations and types
// across groups 0-7 (spec/ast.md §5.11, §18.4, spec/types.md §8.4, WP-3784):
// converted non-type template arguments, noexcept-specifiers on explicit
// instantiations and friend specializations, declarator qualifier template
// arguments, _BitInt widths (direct and via macro), placeholder type-constraint
// arguments, explicit instantiation template-id arguments, destructor name
// template arguments, and vector_size attribute arguments.
//@ written-refs: written-expr-owners.refs
constexpr int f(int) { return 4; }
constexpr int f(long) { return 8; }
namespace n { constexpr int k = 1; }
template<int N> struct S {};
template<> struct S<n::k> {};
S<n::k> s_var;
template<class T> void g(T) noexcept(noexcept(f(T()))) {}
template void g<long>(long) noexcept(noexcept(f(1L)));
struct Host {
  friend void g<short>(short) noexcept(noexcept(f(1L)));
};
template<int N> struct X { static int m; ~X() {} };
template<> int X<f(1L)>::m = 1;
#define SZ f(1L)
_BitInt(f(1L)) bi_direct = 0;
_BitInt(SZ) bi_macro = 0;
template<class T, int N> concept C = true;
C<f(1L)> auto c_var = 0;
int *c_new() { return new C<f(1L)> auto(0); }
template<int N> void h() {}
template void h<f(1L)>();
void destroy(X<8> *p) { p->~X<f(1L)>(); }
typedef int vec_t __attribute__((vector_size(f(1L))));
vec_t v_gnu;
