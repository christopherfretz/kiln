#include "prelude1589.h"
// c1: F8. declared-only primary, partial rejected by shape
template <class A, class B> struct Q1;
template <class U> struct Q1<U, SN<long>::type> { static constexpr int v = 2; };
template <class U> using C1 = IC<bool, IsC<Q1<U, Meta>>::value>; using c1 = C1<char>;
// c1b: second consumer of the same specialization
template <class U> using C1b = IC<bool, IsC<Q1<U, Meta>>::value || sizeof(U) == 7>; using c1b = C1b<char>;
// c1c: requires-expression reader
template <class U> using C1c = IC<bool, requires { sizeof(Q1<U, Meta>); }>; using c1c = C1c<char>;
// c2: defined primary, partial declared only and matched in one world
template <class A, class B> struct Q2 {};
template <class U> struct Q2<U, SN<long>::type>;
template <class U> using C2 = IC<bool, IsC<Q2<U, Meta>>::value>; using c2 = C2<char>;
template <class U> using C2b = IC<bool, IsC<Q2<U, Meta>>::value || sizeof(U) == 7>; using c2b = C2b<char>;
// c3: ambiguity in one world
template <class A, class B> struct Q3 {};
template <class U> struct Q3<U, Meta> {};
template <class U> struct Q3<SN<long>::type, U> {};
template <class U> using C3 = IC<bool, IsC<Q3<U, Meta>>::value>; using c3 = C3<Meta>;
template <class U> using C3b = IC<bool, IsC<Q3<U, Meta>>::value || sizeof(U) == 7>; using c3b = C3b<Meta>;
// c4: declared-only primary, a deduced partial (not shape-rejected) rejected by a non-deduced context mismatch
template <class A, class B> struct Q4;
template <class U> struct Q4<U, typename Pick<true, SN<long>::type, U>::type> {};
template <class U> using C4 = IC<bool, IsC<Q4<U, Meta>>::value>; using c4 = C4<char>;
// c5: member template partial in a class template, declared-only member primary
template <class T> struct O5 { template <class A, class B> struct I; template <class U> struct I<U, SN<long>::type> {}; };
template <class U> using C5 = IC<bool, IsC<typename O5<int>::template I<U, Meta>>::value>; using c5 = C5<char>;
// c6: out-of-line member partial
template <class T> struct O6 { template <class A, class B> struct I; };
template <class T> template <class U> struct O6<T>::I<U, SN<long>::type> {};
template <class U> using C6 = IC<bool, IsC<typename O6<int>::template I<U, Meta>>::value>; using c6 = C6<char>;
// c7: requires-clause of a partial
template <class A, class B> struct Q7;
template <class U> requires (SN<long>::v == 1) struct Q7<U, Meta> {};
template <class U> using C7 = IC<bool, IsC<Q7<U, Meta>>::value>; using c7 = C7<char>;
// c8: non-type parameter type of a partial
template <class A, auto P> struct Q8;
template <class U, SN<long>::type *P> struct Q8<U, P> {};
template <class U> using C8 = IC<bool, IsC<Q8<U, (Meta *)nullptr>>::value>; using c8 = C8<char>;
// c9: order: attempt, then the partial, then attempts
template <class A, class B> struct Q9;
template <class U> using C9a = IC<bool, IsC<Q9<U, Meta>>::value>; using c9a = C9a<char>;
template <class U> struct Q9<U, SN<long>::type> {};
template <class U> using C9b = IC<bool, IsC<Q9<U, Meta>>::value || sizeof(U) == 7>; using c9b = C9b<char>;
// c10: declared explicit specialization selected by a missed argument
template <class A, class B> struct Q10 {};
template <> struct Q10<char, SN<long>::type>;
template <class U> using C10 = IC<bool, IsC<Q10<U, Meta>>::value>; using c10 = C10<char>;
// c11: partial of an explicitly specialized member template
template <class T> struct O11 { template <class A, class B> struct I; };
template <> template <class A, class B> struct O11<int>::I;
template <> template <class U> struct O11<int>::I<U, SN<long>::type> {};
template <class U> using C11 = IC<bool, IsC<O11<int>::I<U, Meta>>::value>; using c11 = C11<char>;
// c12: both partials declared, the definition lands on one of them
template <class A, class B> struct Q12;
template <class U> struct Q12<U, Meta>;
template <class U> struct Q12<U, Other>;
template <class U> struct Q12<U, SN<long>::type> {};
template <class U> using C12 = IC<bool, IsC<Q12<U, Meta>>::value>; using c12 = C12<char>;
// c13: completion through a base clause, then a member read
template <class A, class B> struct Q13 { static constexpr bool k = false; };
template <class U> struct Q13<U, SN<long>::type> { static constexpr bool k = true; };
template <class U> struct D13 : Q13<U, Meta> {};
template <class U> using C13 = IC<bool, D13<U>::k>; using c13 = C13<char>;
// c14: partial ordering changes the choice (both match, more specialized in one world)
template <class A, class B> struct Q14 { static constexpr bool k = false; };
template <class U, class V> struct Q14<U *, V> { static constexpr bool k = false; };
template <class U> struct Q14<U *, SN<long>::type> { static constexpr bool k = true; };
template <class U> using C14 = IC<bool, Q14<U *, Meta>::k>; using c14 = C14<char>;
#ifdef VALUES
VAL(c1) VAL(c1b) VAL(c1c) VAL(c2) VAL(c2b) VAL(c3) VAL(c3b) VAL(c4) VAL(c5) VAL(c6) VAL(c7) VAL(c8) VAL(c9a) VAL(c9b) VAL(c10) VAL(c11) VAL(c12) VAL(c13) VAL(c14)
#endif
