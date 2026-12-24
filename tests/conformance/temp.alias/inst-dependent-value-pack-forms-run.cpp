// [temp.variadic]/8: which operand forms of an alias argument over an
// unexpanded pack have a value before the expansion does not change what an
// element gives. `differ`: the value differs per element, `true` for `A` and
// `false` for `B`. `below`: a type trait, `true` for both, is part of a form
// that is evaluated in the pattern; the trait is not, so the whole argument
// keeps its expression at clang compat 19 (WP-5845).
//@ expect: run
//@ std: c++20
//@ stdout: 12 12 12 12 12 12 12 12 12 12
//@ stdout: 12 12 12 12
//@ stdout: 11 11 11 11 11 11 11 11 11 11
//@ stdout: 11 11 11 11 11 11 11 11
//@ stdout: 11 11 11 11 11 11
extern "C" int printf(const char *, ...);
template <class...> using V = void;
template <class U, class...> using F = U;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
struct A { int x; };
struct B { int x; double y; B() noexcept(false); };
int ov(long) { return 1; }
int ov(char) { return 2; }
template <class T> T &&dv() noexcept;
template <class W> constexpr bool deduce(W w) { return w; }
template <bool N> struct Member { static constexpr bool f() { return N; } };
constexpr bool id(bool b) { return b; }
struct Named { static constexpr bool id(bool b) { return b; } };
template <class> struct Two { char c[1]; };
template <> struct Two<char[2]> { char c[2]; };
template <> struct Two<char (*)[2]> { char c[2]; };
template <> struct Two<char (&)[2]> { char c[2]; };
template <> struct Two<char (&&)[2]> { char c[2]; };
template <> struct Two<Two<char[2]>> { char c[2]; };
char by_type(A);
int by_type(B);
int two(int a, int b) { return 10 * a + b; }

#define FORM(name, ...) \
  template <class... T> int name(Ct<(__VA_ARGS__), long, char>... v) { return two(ov(v)...); }
// In a fold: clang substitutes an array bound over a pack in no parameter.
#define FOLD(name, ...) \
  template <class... T> int name(int, int) { int r = 0; return ((r = 10 * r + ov(Ct<(__VA_ARGS__), long, char>(1))), ...); }
#define X decltype(T::x)
#define SIZE (sizeof(V<X> *) != 0)
#define TRAIT __is_same(V<X>, void)
namespace differ {
FORM(size, sizeof(F<T, X>) == 4)
FORM(size_expr, sizeof(dv<F<T, X>>()) == 4)
FORM(align, alignof(F<T, X>) == 4)
FORM(no_throw, noexcept(F<T, X>()))
FORM(c_cast, (F<bool, X>)(sizeof(T) == 4))
FORM(static_, static_cast<F<bool, X>>(sizeof(T) == 4))
FORM(functional, bool(sizeof(F<T, X>) == 4))
FORM(unary, !(sizeof(F<T, X>) == 16))
FORM(cond, sizeof(F<T, X>) == 4 ? true : false)
FORM(both, SIZE && sizeof(T) == 4)
FORM(braced, F<bool, X>{sizeof(T) == 4})
FORM(call, id(sizeof(F<T, X>) == 4))
FOLD(bound, sizeof(char[sizeof(F<T, X>)]) == 4)
FORM(call_type, sizeof(by_type(dv<F<T, X>>())) == 1)
}
namespace below {
FORM(plain, TRAIT)
FORM(and_, SIZE && TRAIT)
FORM(or_, !SIZE || TRAIT)
FORM(cond, TRAIT ? SIZE : false)
FORM(cond2, SIZE ? TRAIT : false)
FORM(unary, !!TRAIT)
FORM(c_cast, (F<bool, X>)TRAIT)
FORM(static_, static_cast<bool>(TRAIT))
FORM(functional, bool(TRAIT))
FORM(braced, F<bool, X>{TRAIT})
FORM(call, id(TRAIT))
FORM(call_type, sizeof(by_type(dv<Ct<TRAIT, A, B>>())) == 1)
FORM(call_member, SIZE && Member<TRAIT>::f())
FORM(deduced, deduce(TRAIT))
FOLD(bound, sizeof(char[TRAIT + 1]) == 2)
FOLD(bound_arg, sizeof(F<char[TRAIT + 1], X>) == 2)
FOLD(bound_cast, sizeof((char (&&)[TRAIT + 1])(*dv<char (*)[2]>())) == 2)
FORM(call_static, Named::id(TRAIT))
FOLD(type_array, sizeof(Two<char[TRAIT + 1]>) == 2)
FOLD(type_pointer, sizeof(Two<char (*)[TRAIT + 1]>) == 2)
FOLD(type_lvalue_ref, sizeof(Two<char (&)[TRAIT + 1]>) == 2)
FOLD(type_rvalue_ref, sizeof(Two<char (&&)[TRAIT + 1]>) == 2)
FOLD(type_template_id, sizeof(Two<Two<char[TRAIT + 1]>>) == 2)
FORM(size_type, sizeof(F<Ct<TRAIT, long, char>, X>) == 8)
}
int main() {
#define D(f) differ::f<A, B>(1, 1)
#define W(f) below::f<A, B>(1, 1)
  printf("%d %d %d %d %d ", D(size), D(size_expr), D(align), D(no_throw), D(c_cast));
  printf("%d %d %d %d %d\n", D(static_), D(functional), D(unary), D(cond), D(both));
  printf("%d %d %d %d\n", D(braced), D(call), D(call_type), D(bound));
  printf("%d %d %d %d %d %d ", W(plain), W(and_), W(or_), W(cond), W(cond2), W(unary));
  printf("%d %d %d %d\n", W(c_cast), W(static_), W(functional), W(size_type));
  printf("%d %d %d %d ", W(braced), W(call), W(call_type), W(deduced));
  printf("%d %d %d %d\n", W(call_member), W(bound), W(bound_arg), W(bound_cast));
  printf("%d %d %d ", W(call_static), W(type_array), W(type_pointer));
  printf("%d %d %d\n", W(type_lvalue_ref), W(type_rvalue_ref), W(type_template_id));
}
