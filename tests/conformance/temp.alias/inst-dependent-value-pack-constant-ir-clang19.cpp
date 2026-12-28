// Itanium C++ ABI §5.1.5, spec/sema-templates.md §4.10.
// At level 19 kiln keeps the expression in the symbol when a constant
// beside the pack operand falls outside the forms it evaluates (WP-5845).
// Clang 19 takes the value of the whole argument before expansion, so all
// thirteen g symbols end in DpN1CILb1ET_cE4typeE.
//@ expect: ir
//@ xfail(kiln): a constant beside the operand keeps the expression in the symbol (WP-6382)
//@ requires: clang<22
//@ std: c++20
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
struct A { int x; };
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
FORM(FloatingPoint, SIZE == 8 && 1.5 > 1.0)
FORM(StringSize, SIZE == 8 && sizeof("ab") == 3)
FORM(StringElement, SIZE == 8 && "ab"[0] == 'a')
FORM(Trait, SIZE == 8 && __is_same(int, int))
