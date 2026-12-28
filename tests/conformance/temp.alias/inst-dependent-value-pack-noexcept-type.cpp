// [temp.alias]/2, [temp.variadic]/8. Substitute the trait in the
// template argument of nx before testing noexcept. Each element then
// contributes the size of a pointer.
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
