#include "prelude1589.h"
template <auto F> using CallF = IC<bool, F()>;
template <template <class> class TT> using UseT = IC<bool, __is_same(TT<int>, Meta)>;
template <template <class> class TT> using UseC = IC<bool, TT<int>::val>;
// n12: member alias template of a specialization chosen by a missed partial head, as a template template argument
template <class A, class B> struct E12 { template <class> using Al = Other; };
template <class U> struct E12<U, SN<long>::type> { template <class> using Al = Meta; };
using n12 = UseT<E12<char, Meta>::Al>;
// n13: member alias template of an explicit specialization
template <class A> struct E13 { template <class> using Al = Other; };
template <> struct E13<SN<long>::type> { template <class> using Al = Meta; };
using n13 = UseT<E13<Meta>::Al>;
// n14: member function template specialization through a non-type argument
template <class A, class B> struct E14 { template <class Y> static constexpr bool f() { return false; } };
template <class U> struct E14<U, SN<long>::type> { template <class Y> static constexpr bool f() { return true; } };
using n14 = CallF<&E14<char, Meta>::f<int>>;
// n15: member class template as a template template argument, completed by the reader
template <class A, class B> struct E15 { template <class> struct In { static constexpr bool val = false; }; };
template <class U> struct E15<U, SN<long>::type> { template <class> struct In { static constexpr bool val = true; }; };
using n15 = UseC<E15<char, Meta>::In>;
// n16: explicitly specialized member alias template... (not possible); member class template explicitly specialized for one enclosing specialization, as a template template argument
template <class A> struct E16 { template <class> struct In { static constexpr bool val = false; }; };
constexpr int z16 = sizeof(E16<Meta>);
template <> template <class Y> struct E16<SN<long>::type>::In { static constexpr bool val = true; };
using n16 = UseC<E16<Meta>::In>;
// n17: deleted-ness of an explicitly specialized member function, through a non-type argument and a requires-expression
template <auto F> using CanF = IC<bool, !requires { F(); }>;
template <class X> struct E17 { static constexpr bool f() { return false; } };
constexpr int z17 = sizeof(E17<Meta>);
template <> constexpr bool E17<SN<long>::type>::f() = delete;
using n17 = CanF<&E17<Other>::f>;
// n18: member enumerator's enumeration defined in the chosen pattern: value is in the key (identity differs; no flip possible)
#ifdef VALUES
VAL(n12) VAL(n13) VAL(n14) VAL(n15) VAL(n16) VAL(n17)
#endif
