// Itanium C++ ABI 5.1.5, at clang compat 19: an operand of an alias argument
// that does not name the pack does not keep the argument's expression in the
// symbol, whatever its form. Only a part that holds the pack can be without a
// value before the expansion, and `sizeof(V<decltype(T::x)> *)` has one. Each
// `g` has the symbol `..DpN1CILb1ET_cE4typeE`, as with clang 19. The last five
// are forms kiln cannot mangle, so the expression must not reach the symbol
// (WP-5845).
//@ expect: ir
//@ requires: clang<22
//@ std: c++20
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
struct A { int x; };
struct P { int a; int b; };
constexpr unsigned long constant = 8;
enum Enumeration { enumerator = 8 };
template <class T> struct Value { static constexpr unsigned long value = 8; };
struct M {
  unsigned long n;
  static constexpr unsigned long size = 8;
  constexpr unsigned long get() const { return n; }
  constexpr operator unsigned long() const { return n; }
};
constexpr M object{8};
constexpr unsigned long with_default(unsigned long n = 8) { return n; }

#define FORM(name, ...) \
  template <class... T> struct name { template <class... U> static int g(Ct<(__VA_ARGS__), U, char>...) { return 1; } }; \
  int use_##name = name<A>::g<long>(1);
#define SIZE sizeof(V<decltype(T::x)> *)
FORM(Variable, SIZE == constant)
FORM(Enumerator, SIZE == enumerator)
FORM(StaticMember, SIZE == M::size)
FORM(MemberOfSpecialization, SIZE == Value<int>::value)
FORM(NullPointer, SIZE == 8 && nullptr == nullptr)
FORM(DefaultArgument, SIZE == with_default())
FORM(MemberCall, SIZE == object.get())
FORM(Conversion, SIZE == object)
FORM(MemberAccess, SIZE == object.n)
FORM(Offsetof, SIZE == __builtin_offsetof(P, b) * 2)
FORM(Generic, SIZE == _Generic(0, int: 8, default: 4))
FORM(ChooseExpr, SIZE == __builtin_choose_expr(1, 8, 4))
FORM(BitCast, SIZE == __builtin_bit_cast(unsigned long, 8l))
FORM(Line, SIZE == __builtin_LINE() * 0 + 8)
