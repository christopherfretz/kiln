#include "prelude1589.h"
template <class T> concept CE = requires { typename IC<int, T::s>; };
template <class T> concept CF = requires { typename IC<int, T::f()>; };
// i1: out-of-line member definitions of a partial specialization chosen by a missed argument
template <class A, class B> struct R1 {};
template <class U> struct R1<U, Meta> { static const int s; static constexpr int f(); struct In; template <class X> struct MT; enum class E : int; };
template <class U> struct R1<U, Other> { static const int s; static constexpr int f(); struct In; template <class X> struct MT; enum class E : int; };
template <class U> constexpr int R1<U, SN<long>::type>::s = 1;
template <class U> constexpr int R1<U, SN<long>::type>::f() { return 1; }
template <class U> struct R1<U, SN<long>::type>::In {};
template <class U> template <class X> struct R1<U, SN<long>::type>::MT {};
template <class U> enum class R1<U, SN<long>::type>::E : int { e };
template <class U> using I1s = IC<bool, CE<R1<U, Meta>>>; using i1s = I1s<char>;
template <class U> using I1f = IC<bool, CF<R1<U, Meta>>>; using i1f = I1f<char>;
template <class U> using I1c = IC<bool, IsC<typename R1<U, Meta>::In>::value>; using i1c = I1c<char>;
template <class U> using I1m = IC<bool, IsC<typename R1<U, Meta>::template MT<U>>::value>; using i1m = I1m<char>;
template <class U> using I1e = IC<bool, requires { R1<U, Meta>::E::e; }>; using i1e = I1e<char>;
// i2: members of explicit specializations: a declaration with no template head
template <class A> struct R2 {};
template <> struct R2<Meta> { static const int s; static constexpr int f(); struct In; };
template <> struct R2<Other> { static const int s; static constexpr int f(); struct In; };
constexpr int R2<SN<long>::type>::s = 1;
constexpr int R2<SN<long>::type>::f() { return 1; }
struct R2<SN<long>::type>::In {};
template <class U> using I2s = IC<bool, CE<R2<typename Pick<sizeof(U) == 1, Meta, int>::type>>>; using i2s = I2s<char>;
template <class U> using I2f = IC<bool, CF<R2<typename Pick<sizeof(U) == 1, Meta, int>::type>>>; using i2f = I2f<char>;
template <class U> using I2c = IC<bool, IsC<typename R2<typename Pick<sizeof(U) == 1, Meta, int>::type>::In>::value>; using i2c = I2c<char>;
// i3: members of non-template classes named through a missed base choice
using MO = Pick<__is_same(SN<long>::type, Meta), MB, OB>::type;
constexpr int MO::s = 1;
struct MO::In {};
constexpr int Pick<__is_same(SN<long>::type, Meta), MB, OB>::type::s2 = 1;
template <class U> using I3s = IC<bool, CE<typename Pick<sizeof(U) == 1, MB, int>::type>>; using i3s = I3s<char>;
template <class U> using I3c = IC<bool, IsC<typename Pick<sizeof(U) == 1, MB, int>::type::In>::value>; using i3c = I3c<char>;
// i4: explicit specialization of a member of a class template specialization chosen by a missed argument (matrix X10d form, reversed reader)
template <class X> struct R4 { static const int s; static constexpr int f(); struct In; };
template <> constexpr int R4<SN<long>::type>::s = 1;
template <> constexpr int R4<SN<long>::type>::f() { return 1; }
template <> struct R4<SN<long>::type>::In {};
template <class U> using I4s = IC<bool, CE<R4<typename Pick<sizeof(U) == 1, Meta, int>::type>>>; using i4s = I4s<char>;
template <class U> using I4f = IC<bool, CF<R4<typename Pick<sizeof(U) == 1, Meta, int>::type>>>; using i4f = I4f<char>;
template <class U> using I4c = IC<bool, IsC<typename R4<typename Pick<sizeof(U) == 1, Meta, int>::type>::In>::value>; using i4c = I4c<char>;
// i5: member template of a partial: out-of-line member template partial
template <class A, class B> struct R5 {};
template <class U> struct R5<U, Meta> { template <class X, class Y> struct MT; };
template <class U> struct R5<U, Other> { template <class X, class Y> struct MT; };
template <class U> template <class X> struct R5<U, SN<long>::type>::MT<X, int> {};
template <class U> using I5 = IC<bool, IsC<typename R5<U, Meta>::template MT<U, int>>::value>; using i5 = I5<char>;
#ifdef VALUES
VAL(i1s) VAL(i1f) VAL(i1c) VAL(i1m) VAL(i1e) VAL(i2s) VAL(i2f) VAL(i2c) VAL(i3s) VAL(i3c) VAL(i4s) VAL(i4f) VAL(i4c) VAL(i5)
#endif
