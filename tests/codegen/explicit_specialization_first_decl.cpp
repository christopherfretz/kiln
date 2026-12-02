// [temp.expl.spec]/7, [basic.link]/4 (WP-3996). Explicit function
// specializations keep the linkage of their template arguments while
// their first declarations belong to the source that declares them.
#include "Inputs/explicit-specialization-first.hpp"
namespace { struct X {}; }
using PublicResult = decltype(legacy::f<Y>(Y{}));
template<> int legacy::f<X>(X) { return 10; }
template<> int legacy::f<Y>(Y) { return 11; }
template<> int legacy::forward<int>(int);
template<> int legacy::forward<int>(int x) { return x + 12; }
template<> int legacy::declared<long>(long);
template<> int legacy::M::member<int>(int x) { return x + 13; }
template<> struct legacy::C<X> {};

int use() {
  return legacy::f(X{}) + legacy::f(Y{}) + legacy::forward(0)
    + legacy::declared(0L) + legacy::M::member(0);
}
