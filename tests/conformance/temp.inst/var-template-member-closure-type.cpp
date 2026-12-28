//@ std: c++20
// WP-5674: instantiating the definition of a static data member template keeps
// the type its declaration was given, also a closure type; only an array of
// unknown bound takes the definition's type.
template<class T> struct Q { template<class U> static inline decltype([] { return 1; }) call = {}; };
template<class T, class U> constexpr bool same = false;
template<class T> constexpr bool same<T, T> = true;
using Before = decltype(Q<int>::call<int>);
auto *pointer = &Q<int>::call<int>;
static_assert(same<Before *, decltype(pointer)>);
static_assert(same<Before, decltype(Q<int>::call<int>)>);
int result = (*pointer)() + Q<int>::call<int>();
