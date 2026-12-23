// kiln++ -std=c++20 -fsyntax-only -fkiln-written-ref-keys -fkiln-dump-written-refs gap3.cpp
// alias:Q<int> reads cert=1 (levels 19 and 22, main 074b58d6 too); sat:C<n::Tag> and deduce:p, which its value uses, read cert=0.
// The same with the use of Q after `x`. Without `int f(Tag)` all three read cert=1.
template <long V> struct I { static constexpr long value = V; };
namespace n { struct Tag {}; }
template <class T> constexpr auto p(T t) -> decltype(f(t), 0L) { return 0; }
constexpr long p(...) { return 1; }
template <class U> concept C = p(U{}) == 1;
template <class U> struct S { static constexpr bool k = C<U>; };
constexpr long q() { return S<n::Tag>::k; }
template <class T> constexpr long w = q();
template <class T> using Q = I<w<T>>;
#ifndef AFTER
Q<int> s;
#endif
#ifndef CLEAN
namespace n { int f(Tag); }
#endif
long x = p(n::Tag{});
#ifdef AFTER
Q<int> s;
#endif
