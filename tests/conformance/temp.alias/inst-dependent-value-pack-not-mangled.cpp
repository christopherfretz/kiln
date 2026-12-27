// Itanium C++ ABI 5.1.5: operands over the pack `T` that kiln cannot mangle.
// None is of a form that has a value before the expansion for certain, so the
// alias argument keeps its expression, which belongs to the symbol of a member
// template with its own pack (spec/sema-templates.md §4.10):
//   kiln, at 19 and 22, and before WP-5845 at 22
//                   error: cannot yet mangle expression type ..
//                   (CompoundLiteralExpr, ExpressionTraitExpr,
//                   GenericSelectionExpr, ChooseExpr, BuiltinBitCastExpr), and
//                   error: ?: operator with omitted middle operand ..
//                   for `omitted` (WP-6382)
//   clang 19 and 22, and kiln before WP-5845 at 19
//                   accepted; the symbol has the value of the argument
//@ expect: run
//@ std: c++20
//@ xfail(kiln): the expressions cannot be mangled (WP-6382)
//@ stdout: 1 1 1 1 1 1
extern "C" int printf(const char *, ...);
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
struct A { int x; };
int array[2];
#define TRAIT __is_same(V<decltype(T::x)>, void)
#define SIZE (sizeof(V<decltype(T::x)> *) == 8)
#define FORM(name, ...) template <class... U> static int name(Ct<(__VA_ARGS__), U, char>...) { return 1; }
template <class... T> struct O {
  FORM(literal, sizeof((int[]){TRAIT, 1}) == 8)
  FORM(lvalue, __is_lvalue_expr(array[TRAIT]))
  FORM(generic, _Generic(0, int: SIZE, default: false))
  FORM(choose, __builtin_choose_expr(true, SIZE, false))
  FORM(bit_cast, __builtin_bit_cast(bool, SIZE))
  FORM(omitted, (SIZE ?: false))
};
int main() {
  printf("%d %d %d %d %d %d\n", O<A>::literal<long>(1), O<A>::lvalue<long>(1), O<A>::generic<long>(1),
         O<A>::choose<long>(1), O<A>::bit_cast<long>(1), O<A>::omitted<long>(1));
}
