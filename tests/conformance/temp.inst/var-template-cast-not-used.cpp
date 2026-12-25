//@ expect: compile-ok
//@ std: c++20
// WP-5674: a template that is not instantiated makes no use of what a C-style
// or functional cast with a value-dependent operand calls: none of these
// bodies is instantiated.
template<class T> int bad() { static_assert(sizeof(T) == 100); return 0; }
template<class U> struct Argument { int a; Argument(int x, int y = bad<U>()) : a(x + y) { bad<U>(); } };
template<class U> struct Member { int a, b = bad<U>(); };
struct Any { int a; template<class X> Any(X x, int y = bad<X>()) : a(x + y) { bad<X>(); } };
template<class U> struct Object { int a; Object(int x) : a(x) {} ~Object() { bad<U>(); } };
template<class U> struct Convert { int a; explicit operator int() const { return bad<U>(); } };
#define D(n) (n + 0 * (int)sizeof(T))
template<class T> int cast() {
  return Argument<int>(D(1)).a + ((Member<int>)(D(1))).b + Any(D(1)).a + ((const Object<int> &)(D(1))).a +
         (int)Convert<int>{D(1)};
}
