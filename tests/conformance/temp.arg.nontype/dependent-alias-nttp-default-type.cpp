// WP-4545: an alias body uses the substituted type of a defaulted
// non-type template parameter even if the default has another type.
//@ expect: compile-ok
//@ std: c++20
using size_type = decltype(sizeof(0));
template<size_type N> struct W {};
template<class T> constexpr size_type value = 0;
template<size_type N> constexpr size_type value<W<N>> = N;
template<class T, decltype(T{} + 0L) N = 0>
using Default = W<sizeof(N)>;
template<class T, class U, decltype(T{} + U{}) N = sizeof(T)>
using DependentDefault = W<sizeof(N)>;
template<class T, class U, decltype(U{} + short{}) N = sizeof(T)>
using KnownParameter = W<sizeof(N)>;
template<class T> constexpr auto via = value<Default<T>>;
template<class T> constexpr auto via_dependent = value<DependentDefault<T, short>>;
template<class T> constexpr auto via_known = value<KnownParameter<T, short>>;
static_assert(via<int> == sizeof(long));
static_assert(via_dependent<int> == sizeof(int));
static_assert(via_known<int> == sizeof(int));

template<class T, decltype(T{} + 0L) N = 0>
constexpr auto variable = sizeof(N);
template<class T> constexpr auto via_variable = variable<T>;
static_assert(via_variable<int> == sizeof(long));

template<class T, decltype(T{} + 0L) N = 0>
struct Class { static constexpr auto size = sizeof(N); };
template<class T> constexpr auto via_class = Class<T>::size;
static_assert(via_class<int> == sizeof(long));

template<class T, decltype(T::width) N = 0>
using Width = W<sizeof(N)>;
template<class T> concept Valid = requires { typename Width<T>; };
struct HasWidth { static constexpr long width = 0; };
static_assert(Valid<HasWidth>);
static_assert(!Valid<int>);
