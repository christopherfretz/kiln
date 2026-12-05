// [temp.arg.nontype]/1 and [dcl.type.auto.deduct]/4 (WP-4609).
// An lvalue argument collapses a forwarding reference parameter to its lvalue reference type.
//@ std: c++20
//@ oracle: gcc

int value;
const int other = 0;
int array[2];
int function();
struct NonStructural { private: int member; };
NonStructural object;

template<auto&& Ref> struct Forward {
  using Type = decltype(Ref);
  static constexpr auto address = &Ref;
};
static_assert(__is_same(Forward<value>::Type, int&));
static_assert(__is_same(Forward<other>::Type, const int&));
static_assert(__is_same(Forward<array>::Type, int (&)[2]));
static_assert(__is_same(Forward<function>::Type, int (&)()));
static_assert(__is_same(Forward<object>::Type, NonStructural&));
static_assert(Forward<value>::address == &value);

template<auto&& Ref = value> struct Default { using Type = decltype(Ref); };
static_assert(__is_same(Default<>::Type, int&));
template<auto&&... Refs> struct Pack {};
using Many = Pack<value, other, array, function, object>;

struct Source { static inline int value; };
template<class T> using Alias = Forward<T::value>;
static_assert(__is_same(Alias<Source>::Type, int&));
static_assert(Alias<Source>::address == &Source::value);

template<auto R> struct ByValue { using Type = decltype(R); };
template<auto& R> struct ByReference { using Type = decltype(R); };
template<decltype(auto) R> struct ByDecltype { using Type = decltype(R); };
static_assert(__is_same(ByValue<other>::Type, int));
static_assert(__is_same(ByReference<value>::Type, int&));
static_assert(__is_same(ByDecltype<(value)>::Type, int&));
