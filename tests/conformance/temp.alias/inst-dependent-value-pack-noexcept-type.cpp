// [temp.alias]/2, [temp.variadic]/8: an alias argument that names a function
// template specialization over a pack, `noexcept(nx<TRAIT>())`, beside a
// dependent type argument. At clang compat 19 the trait is evaluated in the
// pattern, so the alias is formed with the value there (WP-6382); at 22 the
// trait has no value there and each element resolves the call (WP-5832). kiln
// crashed at the call before (WP-6028). At 22 the symbol of `f` holds the
// expression, where clang 22 has the value (WP-6037).
//@ expect: run
//@ std: c++20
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
