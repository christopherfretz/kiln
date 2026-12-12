#include "prelude1589.h"
template <auto F> using CallF = IC<bool, F()>;
template <const bool &R> using RdR = IC<bool, R>;
// w1: variable template partial specialization, specialization through a reference argument
template <class A, class B> constexpr bool vn = false;
template <class U> constexpr bool vn<U, SN<long>::type> = true;
using w1 = RdR<vn<char, Meta>>;
// w2: function template explicit specialization, specialization through a non-type argument
template <class X> constexpr bool fn() { return false; }
template <> constexpr bool fn<SN<long>::type>() { return true; }
using w2 = CallF<&fn<Meta>>;
// w3: variable template explicit specialization through a reference argument
template <class A> constexpr bool ve = false;
template <> constexpr bool ve<SN<long>::type> = true;
using w3 = RdR<ve<Meta>>;
// w4: member variable template partial of a class, through a reference argument
struct M4 { template <class A, class B> static constexpr bool vn = false; };
template <class U> constexpr bool M4::vn<U, SN<long>::type> = true;
using w4 = RdR<M4::vn<char, Meta>>;
// w5: function template overload added by a missed declaration; address taken at namespace scope
template <class X> constexpr bool fo(X *) { return false; }
template <class X> constexpr bool fo(typename Pick<__is_same(SN<long>::type, Meta), X, void>::type *) { return true; }
#ifdef VALUES
VAL(w1) VAL(w2) VAL(w3) VAL(w4)
#endif
