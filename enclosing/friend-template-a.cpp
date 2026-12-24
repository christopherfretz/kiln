// c++ -std=c++20 -pedantic-errors friend-template-a.cpp && ./a.out   ->  expected: 7 with all five compilers
// A friend function template of a class template. No<U> is false. Twin without the friend.
extern "C" int printf(const char *, ...);
struct X { };
struct Y { };
template <class T> struct Tag { friend constexpr auto probe(Tag); };
template <class T> struct Named { int member; };
template <class T> concept Instantiated = requires { probe(Tag<T>{}); };
template <class T> concept No = sizeof(T) == 77;
template <class T> struct Outer {
  template <class U> requires No<U> && (sizeof(Named<T>) > 0) friend int f(Outer, U) { return 1; }
};
int f(...);
int use = sizeof(f(Outer<X>{}, Y{}));
// 7: nothing instantiated Named<X>. 50: the operand behind the false conjunct was instantiated.
constexpr int value = Instantiated<X> ? 50 : 7;
int main() { printf("%d\n", value); }
