// WP-4549: unevaluated data-member expressions and pointer-to-member operands remain valid.
//@ expect: compile-ok
//@ strict-diags
struct P { int field; void pf(); };
using Direct = decltype(P::field);
using Comma = decltype(P::field, 0);
using Comparison = decltype(P::field == 0);
using Conditional = decltype(true ? P::field : 0);
using Size = decltype(sizeof(P::field));
using Address = decltype((&P::pf, 0));
static_assert(__is_same(Direct, int) && __is_same(Comma, int));
static_assert(__is_same(Comparison, bool) && __is_same(Conditional, int));
static_assert(__is_same(Size, decltype(sizeof(int))) && __is_same(Address, int));

struct Q : P {
  using Member = decltype(P::field, 0);
  auto use_this() -> decltype(P::pf(), 0);
};
template<class T, class = decltype(T::field, 0)> struct Default {};
Default<P> typed;

struct Static { static void pf(); };
template<class T> constexpr bool probe(decltype(T::pf, 0)*) { return true; }
template<class T> constexpr bool probe(...) { return false; }
static_assert(!probe<P>(nullptr) && probe<Static>(nullptr));
