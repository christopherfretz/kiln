// Itanium C++ ABI 5.1.5, [temp.type]/1: a template argument that is not
// value-dependent is mangled as its value, also when its expression holds the
// pack of an enclosing template. At clang compat 19 each `g`, a member
// template with a pack of its own, has the symbol `..DpN1CILb1ET_cE4typeE`, as
// with clang 19, whatever the form of the operand (WP-6382).
//   VarTemplate, NegatedTrait, SizeofTrait, SizeofType
//             a type trait over the pack, or a variable template that could
//             hold one (WP-6037)
//   Literal to Omitted
//             forms that kiln cannot mangle: the expression must not reach
//             the symbol
// Not here: `Bool<SIZE == 8>::value`, a member of a class template
// specialization with the pack in a template argument that is no type, keeps
// its expression in kiln's symbol, as before
// (inst-dependent-value-pack-class-argument.cpp).
//@ expect: ir
//@ requires: clang<22
//@ std: c++20
template <class...> using V = void;
template <class U, class...> using F = U;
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
  constexpr bool same(unsigned long o) const { return n == o; }
  template <class T> static constexpr T pass(T t) { return t; }
};
constexpr M object{8};
constexpr unsigned long with_default(unsigned long n = 8) { return n; }
struct Eight { int v; constexpr Eight(int i) : v(i) {} };
constexpr bool operator==(unsigned long a, Eight b) { return a == (unsigned long)b.v; }
struct Truth { bool b; };
template <class T> constexpr T deduced(T t) { return t; }
template <class X, class Y> constexpr bool same = false;
template <class X> constexpr bool same<X, X> = true;
template <class T> struct Hold { T v; };
constexpr int at(const char *p, unsigned long n) { return p[n]; }
constexpr int array[2] = {4, 8};
int variable;

#define FORM(name, ...) \
  template <class... T> struct name { template <class... U> static int g(Ct<(__VA_ARGS__), U, char>...) { return 1; } }; \
  int use_##name = name<A>::g<long>(1);
#define SIZE sizeof(V<decltype(T::x)> *)
#define TRAIT __is_same(V<decltype(T::x)>, void)
// A constant beside the operand with the pack.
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
FORM(Line, SIZE == __builtin_LINE() * 0 + 8)
// The pack below the form.
FORM(TemplateCall, deduced(SIZE == 8))
FORM(MemberCallArgument, object.same(SIZE))
FORM(StaticTemplateCall, M::pass(SIZE == 8))
FORM(Operator, SIZE == Eight(8))
FORM(Subscript, array[SIZE == 8] == 8)
FORM(Constructor, Truth{SIZE == 8}.b)
FORM(ConstCast, const_cast<const bool &>((const bool &)(SIZE == 8)))
FORM(New, noexcept(new char[SIZE]) || true)
FORM(Throw, noexcept(throw SIZE) == false)
FORM(Trait, TRAIT)
FORM(VarTemplate, same<V<decltype(T::x)>, void>)
template <bool B> constexpr bool flag = B;
FORM(VarValue, flag<SIZE == 8>)
FORM(NegatedTrait, !__is_same(V<decltype(T::x)>, int))
FORM(SizeofTrait, sizeof(TRAIT ? 1 : 2) == 4)
FORM(SizeofType, sizeof(Hold<char[TRAIT + 1]> *) == 8)
FORM(StringSubscript, "ab"[SIZE - 8] == 'a')
FORM(StringArgument, at("ab", SIZE - 8) == 'a')
FORM(Real, __real__(deduced(SIZE) * 1.0) == 8)
FORM(Literal, sizeof((int[]){TRAIT, 1}) == 8)
FORM(LvalueTrait, __is_lvalue_expr(array[TRAIT]))
FORM(Generic, _Generic(0, int: SIZE == 8, default: false))
FORM(Choose, __builtin_choose_expr(true, SIZE == 8, false))
FORM(BitCast, __builtin_bit_cast(bool, SIZE == 8))
FORM(Omitted, (SIZE == 8) ?: false)
