#include "prelude1589.h"
template <auto F> using CallF = IC<bool, F()>;
template <const bool &R> using RdR = IC<bool, R>;
template <const int &R> using RdI = IC<bool, R == 1>;
// b1: in-class static data member initializer with a missed read, through a reference argument
template <class T> struct H1 { static constexpr bool s = SN<long>::v == 2; };
using b1 = RdR<H1<Meta>::s>;
// b2: member typedef chosen by a missed read decides a member's type and value, through a reference argument
template <class T> struct H2 { using ty = SN<long>; static constexpr int s = ty::v; };
using b2 = RdI<H2<Meta>::s>;
// b3: base chosen by a missed read; member function inherited, through a non-type argument
struct BM { static constexpr bool f() { return true; } }; struct BO { static constexpr bool f() { return false; } };
template <class T> struct H3 : Pick<__is_same(SN<long>::type, Meta), BM, BO>::type {};
using b3 = CallF<&H3<Meta>::f>;
// b4: member function whose body calls a sibling picked by a missed member typedef
template <class T> struct H4 { using ty = SN<long>; static constexpr bool f() { return ty::v == 2; } };
using b4 = CallF<&H4<Meta>::f>;
// b5: out-of-line static data member of a class template, missed initializer, through a reference argument
template <class T> struct H5 { static const bool s; };
template <class T> constexpr bool H5<T>::s = SN<long>::v == 2;
using b5 = RdR<H5<Meta>::s>;
#ifdef VALUES
VAL(b1) VAL(b2) VAL(b3) VAL(b4) VAL(b5)
#endif
