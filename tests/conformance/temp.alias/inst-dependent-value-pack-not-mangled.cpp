// Itanium C++ ABI §5.1.5, spec/sema-templates.md §4.10. Clang encodes
// the value of each alias argument. Before WP-5845 kiln accepted these
// forms at level 19. Now at both levels it keeps the expression and
// reports "cannot yet mangle expression type" for ExpressionTraitExpr,
// GenericSelectionExpr, ChooseExpr, BuiltinBitCastExpr, OffsetOfExpr and
// SourceLocExpr. For omitted it diagnoses the missing middle operand.
//@ expect: run
//@ std: c++20
//@ xfail(kiln): kiln cannot mangle these alias arguments (WP-6382)
//@ stdout: 1 1 1 1 1 1 1 1 1 1 1
extern "C" int printf(const char *, ...);
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
struct A { int x; };
struct P { int a; int b; };
int array[2];
#define TRAIT __is_same(V<decltype(T::x)>, void)
#define SIZE (sizeof(V<decltype(T::x)> *) == 8)
#define FORM(name, ...) template <class... U> static int name(Ct<(__VA_ARGS__), U, char>...) { return 1; }
template <class... T> struct O {
  FORM(lvalue, __is_lvalue_expr(array[TRAIT]))
  FORM(generic, _Generic(0, int: SIZE, default: false))
  FORM(choose, __builtin_choose_expr(true, SIZE, false))
  FORM(bit_cast, __builtin_bit_cast(bool, SIZE))
  FORM(omitted, (SIZE ?: false))
  FORM(offset, SIZE && __builtin_offsetof(P, b) == 4)
  FORM(generic_constant, SIZE && _Generic(0, int: 8, default: 4) == 8)
  FORM(choose_constant, SIZE && __builtin_choose_expr(1, 8, 4) == 8)
  FORM(cast_constant, SIZE && __builtin_bit_cast(unsigned long, 8l) == 8)
  FORM(line, SIZE && __builtin_LINE() > 0)
  FORM(column, SIZE && __builtin_COLUMN() > 0)
};
int main() {
  printf("%d %d %d %d %d ", O<A>::lvalue<long>(1), O<A>::generic<long>(1),
         O<A>::choose<long>(1), O<A>::bit_cast<long>(1), O<A>::omitted<long>(1));
  printf("%d %d %d %d %d %d\n", O<A>::offset<long>(1), O<A>::generic_constant<long>(1),
         O<A>::choose_constant<long>(1), O<A>::cast_constant<long>(1),
         O<A>::line<long>(1), O<A>::column<long>(1));
}
