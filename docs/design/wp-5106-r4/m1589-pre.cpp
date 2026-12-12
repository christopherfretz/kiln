#include "prelude1589.h"
template <class T> using RdV = IC<bool, T::val>;
template <class T> using RdS = IC<bool, T::s>;
template <class T> using RdF = IC<bool, T::f()>;
template <class T> using RdC = IC<bool, IsC<T>::value>;
template <class T> using RdI = IC<bool, T::In::val>;
// t1: explicit specialization of a class, name formed before it
template <class X> struct E1 { static constexpr bool val = false; };
using e1m = E1<Meta>;
template <> struct E1<SN<long>::type> { static constexpr bool val = true; };
using t1 = RdV<e1m>;
// t1b: the same, the name formed in an alias template before
template <class X> struct E1b { static constexpr bool val = false; };
template <class U> using E1bA = E1b<U>;
using e1bm = E1bA<Meta>;
template <> struct E1b<SN<long>::type> { static constexpr bool val = true; };
using t1b = RdV<e1bm>;
// t2: partial specialization, name formed before it
template <class X, class Y> struct P2 { static constexpr bool val = false; };
using p2m = P2<char, Meta>;
template <class X> struct P2<X, SN<long>::type> { static constexpr bool val = true; };
using t2 = RdV<p2m>;
// t3: explicit specialization of a static data member, class named and completed before
template <class X> struct E3 { static const bool s; };
template <class X> constexpr bool E3<X>::s = false;
using e3m = E3<Meta>;
constexpr int e3z = sizeof(E3<Meta>);
template <> constexpr bool E3<SN<long>::type>::s = true;
using t3 = RdS<e3m>;
// t4: explicit specialization of a member function, class named and completed before
template <class X> struct E4 { static constexpr bool f() { return false; } };
using e4m = E4<Meta>;
constexpr int e4z = sizeof(E4<Meta>);
template <> constexpr bool E4<SN<long>::type>::f() { return true; }
using t4 = RdF<e4m>;
// t5: explicit specialization of a member class, class named and completed before
template <class X> struct E5 { struct In { static constexpr bool val = false; }; };
using e5m = E5<Meta>;
constexpr int e5z = sizeof(E5<Meta>);
template <> struct E5<SN<long>::type>::In { static constexpr bool val = true; };
using t5 = RdI<e5m>;
// t6: declared explicit specialization (incomplete), name formed before
template <class X> struct E6 {};
using e6m = E6<Meta>;
template <> struct E6<SN<long>::type>;
using t6 = RdC<e6m>;
// t7: default template argument added by a redeclaration, name with explicit arguments formed before (identity cannot flip)
// t8: variable template explicit specialization; reader gets the class holding a reference
template <class X> constexpr bool ev8 = false;
template <class X> struct H8 { static constexpr bool val = ev8<X>; };
using h8m = H8<Meta>;
template <> constexpr bool ev8<SN<long>::type> = true;
using t8 = RdV<h8m>;
// t9: function template explicit specialization; reader gets the class holding the call
template <class X> constexpr bool ef9(X) { return false; }
template <class X> struct H9 { static constexpr bool val = ef9(X{}); };
using h9m = H9<Meta>;
template <> constexpr bool ef9<SN<long>::type>(SN<long>::type) { return true; }
using t9 = RdV<h9m>;
// t10: member template explicit specialization of a member class template
template <class X> struct E10 { template <class Y> struct In { static constexpr bool val = false; }; };
using e10m = E10<Meta>::In<int>;
template <> template <class Y> struct E10<SN<long>::type>::In { static constexpr bool val = true; };
using t10 = RdV<e10m>;
#ifdef VALUES
VAL(t1) VAL(t1b) VAL(t2) VAL(t3) VAL(t4) VAL(t5) VAL(t6) VAL(t8) VAL(t9) VAL(t10)
#endif
