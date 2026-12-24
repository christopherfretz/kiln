// c++ -std=c++20 -pedantic-errors template-template-parameter-b.cpp && ./a.out   ->  expected: 50 with g++ 13, 14, 16.1; 7 with clang++ 19, 22
// A template template parameter in a class template. No<U> is false. Twin with the friend.
extern "C" int printf(const char *, ...);
struct X { };
struct Y { };
template <class T> struct Tag { friend constexpr auto probe(Tag); };
template <class T> struct Named { friend constexpr auto probe(Tag<T>) { return 1; } int member; };
template <class T> concept Instantiated = requires { probe(Tag<T>{}); };
template <class T> concept No = sizeof(T) == 77;
template <class T> struct Outer {
  template <template <class U> requires No<U> && (sizeof(Named<T>) > 0) class TT> struct Inner { };
};
Outer<X> use;
// 7: nothing instantiated Named<X>. 50: the operand behind the false conjunct was instantiated.
constexpr int value = Instantiated<X> ? 50 : 7;
int main() { printf("%d\n", value); }
