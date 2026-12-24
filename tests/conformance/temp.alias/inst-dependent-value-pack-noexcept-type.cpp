// [temp.alias]/2, [temp.variadic]/8: an alias argument that names a function
// template specialization over a pack, `noexcept(nx<TRAIT>())`, beside a
// dependent type argument. The trait is not evaluated in the pattern and the
// function is not chosen again for the elements (WP-6028), so the type of the
// parameter stays unresolved: kiln crashes at the call at clang compat 19 and
// 22, before and after WP-5845.
//@ expect: run
//@ std: c++20
//@ xfail(kiln): WP-6028, UnresolvedLookupExpr in codegen
//@ stdout: 16
extern "C" int printf(const char *, ...);
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
template <bool B> int nx() noexcept(B);
struct A { int x; };
struct B { int x; double y; };
template <class... T> int f(Ct<noexcept(nx<__is_same(V<decltype(T::x)>, void)>()), T *, char>... v) { return (sizeof(v) + ...); }
int main() { printf("%d\n", f<A, B>(nullptr, nullptr)); }
