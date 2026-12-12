#include "prelude1589.h"
struct Base {};
// s1: selection inside a deduction (function template SFINAE)
template <class A, class B> struct S1;
template <class U> struct S1<U, SN<long>::type> {};
template <class T, class = decltype(sizeof(S1<T, Meta>))> constexpr bool g1(int) { return true; }
template <class T> constexpr bool g1(long) { return false; }
template <class U> using D1 = IC<bool, g1<U>(0)>; using d1 = D1<char>;
// s2: silent completion by a pointer conversion
template <class A, class B> struct S2;
template <class U> struct S2<U, SN<long>::type> : Base {};
template <class U> using D2 = IC<bool, __is_convertible(S2<U, Meta> *, Base *)>; using d2 = D2<char>;
// s3: name formed through a template template parameter
template <class A, class B> struct S3;
template <class U> struct S3<U, SN<long>::type> {};
template <template <class, class> class TT, class U> using D3 = IC<bool, IsC<TT<U, Meta>>::value>; using d3 = D3<S3, char>;
// s4: trait-form variable template initializer
template <class T> inline constexpr bool is_c_v = requires { sizeof(T); };
template <class A, class B> struct S4;
template <class U> struct S4<U, SN<long>::type> {};
template <class U> using D4 = IC<bool, is_c_v<S4<U, Meta>>>; using d4 = D4<char>;
// s5: concept
template <class T> concept Complete = requires { sizeof(T); };
template <class A, class B> struct S5;
template <class U> struct S5<U, SN<long>::type> {};
template <class U> using D5 = IC<bool, Complete<S5<U, Meta>>>; using d5 = D5<char>;
template <class U> using D5b = IC<bool, Complete<S5<U, Meta>> || sizeof(U) == 7>; using d5b = D5b<char>;
// s6: default template argument key
template <class A, class B> struct S6;
template <class U> struct S6<U, SN<long>::type> {};
template <class U, bool = IsC<S6<U, Meta>>::value> struct DD6 {};
template <class U> using D6 = IC<bool, __is_same(DD6<U>, DD6<U, true>)>; using d6 = D6<char>;
// s7: requires-clause of a function template
template <class A, class B> struct S7;
template <class U> struct S7<U, SN<long>::type> {};
template <class T> requires requires { sizeof(S7<T, Meta>); } constexpr bool g7(int) { return true; }
template <class T> constexpr bool g7(long) { return false; }
template <class U> using D7 = IC<bool, g7<U>(0)>; using d7 = D7<char>;
// s8: pre-formed name, completeness asked by a consumer that takes the type
template <class A, class B> struct S8;
template <class U> struct S8<U, SN<long>::type> {};
using s8m = S8<char, Meta>;
template <class T> using D8 = IC<bool, IsC<T>::value>; using d8 = D8<s8m>;
template <class T> using D8c = IC<bool, Complete<T>>; using d8c = D8c<s8m>;
template <class T> using D8v = IC<bool, is_c_v<T>>; using d8v = D8v<s8m>;
// s9: noexcept operand
template <class A, class B> struct S9;
template <class U> struct S9<U, SN<long>::type> { S9() noexcept; };
template <class A> constexpr bool n9(...) { return false; }
template <class A> constexpr auto n9(int) -> decltype(A(), true) { return noexcept(A()); }
template <class U> using D9 = IC<bool, n9<S9<U, Meta>>(0)>; using d9 = D9<char>;
// s10: class partial of a nested class template of an explicit specialization, selection in a base clause of a defined class
template <class A, class B> struct S10 { static constexpr bool k = false; };
template <class U> struct S10<U, SN<long>::type>;
template <class T, class = void> struct U10 : IC<bool, false> {};
template <class T> struct U10<T, decltype(void(T::k))> : IC<bool, true> {};
template <class U> using D10 = IC<bool, U10<S10<U, Meta>>::value>; using d10 = D10<char>;
#ifdef VALUES
VAL(d1) VAL(d2) VAL(d3) VAL(d4) VAL(d5) VAL(d5b) VAL(d6) VAL(d7) VAL(d8) VAL(d8c) VAL(d8v) VAL(d9) VAL(d10)
#endif
