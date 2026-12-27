#pragma once
// What the default argument, the default member initializer, the constructor,
// the conversion function and the destructor of these casts use has its only
// definition where a use instantiates it.
inline int made, gone;
template<int N> struct S { int id; S() : id(N) { ++made; } };
template<class T> T v = T();
template<int N> int value() { return v<S<N>>.id; }
template<class T> struct Tmp { int a; Tmp(int); ~Tmp(); int get() const; };
template<class T> Tmp<T>::Tmp(int x) : a(x) { ++made; }
template<class T> Tmp<T>::~Tmp() { ++gone; }
template<class T> int Tmp<T>::get() const { return a; }
template<class U> struct Argument { int a; Argument(int x, int y = value<1>() + Tmp<U>(2).get()) : a(x + y) {} };
template<class U> struct Member { int a, b = value<3>() + Tmp<U *>(4).get(); };
struct Any { int a; template<class X> Any(X x, int y = value<5>() + (int)sizeof(X)) : a(x + y) {} };
template<class U> struct Object { int a; Object(int x) : a(x) {} ~Object() { gone += value<6>() - 5; } };
template<class U> struct Convert { int a; explicit operator int() const { return a + value<7>(); } };
template<class U> struct Inner { int a; Inner(int x, int y = Argument<U>(value<8>()).a) : a(x + y) {} };
#define D(n) (n + 0 * (int)sizeof(T))
template<class T> int cast() {
  return Argument<int>(D(1)).a + ((Member<int>)(D(1))).b + Any(D(1)).a + ((const Object<int> &)(D(1))).a +
         (int)Convert<int>{D(1)} + Inner<int>(D(1)).a;
}
// 1 + 3, 7, 1 + 5 + 4, 1, 1 + 7, 1 + 8 + 3.
inline int direct() {
  Member<int> m{1};
  return Argument<int>(1).a + m.b + Any(1).a + Object<int>(1).a + (int)Convert<int>{1} + Inner<int>(1).a;
}
