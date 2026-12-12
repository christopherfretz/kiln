#include "prelude1589.h"
template <class T> using RdV = IC<bool, T::val>;
// k1: F8 clean twin: declared-only primary, a clean partial rejected
template <class A, class B> struct K1;
template <class U> struct K1<U, Other> {};
template <class U> using KA1 = IC<bool, IsC<K1<U, Meta>>::value>; using ka1 = KA1<char>;
// k2: a partial's missed body; the reader's specialization comes from the primary
template <class X, class Y> struct K2 { static constexpr bool val = true; };
template <class X> struct K2<X, int> { SN<long> m; static constexpr bool val = true; };
template <class U> using KA2 = IC<bool, K2<U, long>::val>; using ka2 = KA2<char>;
// k3: the same, identity-only reader
template <class U> using KA3 = K2<U, long> *; using ka3 = KA3<char>;
// k4: an explicit specialization's missed body; reader of another specialization, name pre-formed and not
template <class X> struct K4 { static constexpr bool val = true; };
using k4m = K4<char>;
template <> struct K4<int> { SN<long> m; static constexpr bool val = true; };
template <class U> using KA4 = IC<bool, K4<U>::val>; using ka4 = KA4<char>;
using ka4b = RdV<k4m>;
// k5: pre-formed name, a clean explicit specialization after
template <class X> struct K5 { static constexpr bool val = true; };
using k5m = K5<Meta>;
template <> struct K5<Other> { static constexpr bool val = true; };
using ka5 = RdV<k5m>;
// k6: out-of-line static data member of a partial: clean qualifier, missed initializer; reader of a sibling partial's member
template <class A, class B> struct K6 { static constexpr bool val = true; };
template <class U> struct K6<U, Meta> { static const int s; static constexpr bool val = true; };
template <class U> struct K6<U, Other> { static constexpr bool val = true; };
template <class U> constexpr int K6<U, Meta>::s = SN<long>::v;
template <class U> using KA6 = IC<bool, K6<U, Other>::val>; using ka6 = KA6<char>;
// k7: explicit member specialization: clean qualifier, missed initializer; reader of another specialization
template <class X> struct K7 { static const int s; static constexpr bool val = true; };
template <class X> constexpr int K7<X>::s = 0;
template <> constexpr int K7<int>::s = SN<long>::v;
template <class U> using KA7 = IC<bool, K7<U>::val>; using ka7 = KA7<char>;
// k8: member of a class template defined out of line with a missed initializer (matrix X9a), reader of another member
template <class T> struct K8 { static const int s; static constexpr bool val = true; };
template <class T> constexpr int K8<T>::s = SN<long>::v;
template <class U> using KA8 = IC<bool, K8<U>::val>; using ka8 = KA8<char>;
// k9: a class template whose head is clean, body missed: completion through a pre-formed name reads the body anyway (charged); identity-only stays
template <class T> struct K9 { SN<long> m; static constexpr bool val = true; };
template <class U> using KA9 = K9<U> *; using ka9 = KA9<char>;
// k10: partial with a clean head declared-only, matched: incomplete in both worlds
template <class A, class B> struct K10 {};
template <class U> struct K10<U, Meta>;
template <class U> using KA10 = IC<bool, !IsC<K10<U, Meta>>::value>; using ka10 = KA10<char>;
#ifdef VALUES
VAL(ka1) VAL(ka2) VAL(ka4) VAL(ka4b) VAL(ka5) VAL(ka6) VAL(ka7) VAL(ka8) VAL(ka10)
#endif
