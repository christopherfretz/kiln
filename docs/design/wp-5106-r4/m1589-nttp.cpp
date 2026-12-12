#include "prelude1589.h"
template <auto F> using CallF = IC<bool, F()>;
template <const bool &R> using RdR = IC<bool, R>;
// n1: explicitly specialized member function reached through a non-type argument (no completion in the reader)
template <class X> struct E1 { static constexpr bool f() { return false; } };
constexpr int z1 = sizeof(E1<Meta>);
template <> constexpr bool E1<SN<long>::type>::f() { return true; }
using n1 = CallF<&E1<Meta>::f>;
// n2: explicitly specialized static data member through a reference argument
template <class X> struct E2 { static const bool s; };
template <class X> constexpr bool E2<X>::s = false;
constexpr int z2 = sizeof(E2<Meta>);
template <> constexpr bool E2<SN<long>::type>::s = true;
using n2 = RdR<E2<Meta>::s>;
// n3: member function of an explicit specialization of the class, through a non-type argument
template <class X> struct E3 { static constexpr bool f() { return false; } };
template <> struct E3<SN<long>::type> { static constexpr bool f() { return true; } };
using n3 = CallF<&E3<Meta>::f>;
// n4: member of a partial specialization defined out of line, through a non-type argument
template <class A, class B> struct E4 { static constexpr bool f() { return false; } };
template <class U> struct E4<U, Meta> { static constexpr bool f(); };
template <class U> struct E4<U, Other> { static constexpr bool f(); };
template <class U> constexpr bool E4<U, SN<long>::type>::f() { return true; }
template <class U> constexpr bool E4<U, Pick<__is_same(SN<long>::type, Meta), Other, Meta>::type>::f() { return false; }
using n4 = CallF<&E4<char, Meta>::f>;
// n5: the function is called from a namespace-scope constexpr function parsed after the specialization
template <class X> struct E5 { static constexpr bool f() { return false; } };
constexpr int z5 = sizeof(E5<Meta>);
template <> constexpr bool E5<SN<long>::type>::f() { return true; }
constexpr bool g5() { return E5<Meta>::f(); }
using n5 = CallF<&g5>;
// n6: member of the explicit specialization read by a variable template initializer
template <class X> struct E6 { static constexpr bool v = false; };
template <> struct E6<SN<long>::type> { static constexpr bool v = true; };
template <class T> constexpr bool vt6 = T::v;
template <class T> using N6 = IC<bool, vt6<T>>; using n6 = N6<E6<Meta>>;
// n7: member function of a specialization whose pattern a missed partial head chose, through a non-type argument
template <class A, class B> struct E7 { static constexpr bool f() { return false; } };
template <class U> struct E7<U, SN<long>::type> { static constexpr bool f() { return true; } };
using n7 = CallF<&E7<char, Meta>::f>;
// n8: member class of such a specialization, name formed at namespace scope
template <class A, class B> struct E8 { struct In { static constexpr bool val = false; }; };
template <class U> struct E8<U, SN<long>::type> { struct In { static constexpr bool val = true; }; };
template <class T> using RdV = IC<bool, T::val>;
using n8 = RdV<E8<char, Meta>::In>;
// n9: static data member of such a specialization through a reference argument
template <class A, class B> struct E9 { static constexpr bool s = false; };
template <class U> struct E9<U, SN<long>::type> { static constexpr bool s = true; };
using n9 = RdR<E9<char, Meta>::s>;
// n10: member function of an explicit specialization, called from a constexpr function template
template <class X> struct E10 { static constexpr bool f() { return false; } };
template <> struct E10<SN<long>::type> { static constexpr bool f() { return true; } };
template <auto F> constexpr bool call10() { return F(); }
template <auto F> using N10 = IC<bool, call10<F>()>; using n10 = N10<&E10<Meta>::f>;
// k1: clean twin: explicit specialization with a clean head, same shapes
template <class X> struct K1 { static constexpr bool f() { return true; } static const bool s; };
template <class X> constexpr bool K1<X>::s = true;
template <> struct K1<Other> { static constexpr bool f() { return true; } static constexpr bool s = true; };
using k1 = CallF<&K1<Meta>::f>; using k1s = RdR<K1<Meta>::s>;
// k2: clean twin: partial with a clean head
template <class A, class B> struct K2 { static constexpr bool f() { return true; } };
template <class U> struct K2<U, Other> { static constexpr bool f() { return true; } };
using k2 = CallF<&K2<char, Meta>::f>;
#ifdef VALUES
VAL(n7) VAL(n8) VAL(n9) VAL(n10) VAL(k1) VAL(k1s) VAL(k2)
VAL(n1) VAL(n2) VAL(n3) VAL(n4) VAL(n5) VAL(n6)
#endif
