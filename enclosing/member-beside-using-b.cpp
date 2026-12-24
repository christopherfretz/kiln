// c++ -std=c++20 -pedantic-errors member-beside-using-b.cpp && ./a.out   ->  expected: 50 with g++ 16.1 and clang++ 19, 22; 7 with g++ 13, 14
// A member template beside a using-declaration of a base member with the same signature. No<U> is false. Twin with the friend.
extern "C" int printf(const char *, ...);
struct X { };
struct Y { };
template <class T> struct Tag { friend constexpr auto probe(Tag); };
template <class T> struct Named { friend constexpr auto probe(Tag<T>) { return 1; } int member; };
template <class T> concept Instantiated = requires { probe(Tag<T>{}); };
template <class T> concept No = sizeof(T) == 77;
template <class T> struct Base {
  template <class U> requires No<U> && (sizeof(Named<T>) > 0) int m(U);
  int m(...);
};
template <class T> struct Outer : Base<T> {
  using Base<T>::m;
  template <class U> requires No<U> && (sizeof(Named<T>) > 0) int m(U);
};
Outer<X> object;
int use = sizeof(object.m(Y{}));
// 7: nothing instantiated Named<X>. 50: the operand behind the false conjunct was instantiated.
constexpr int value = Instantiated<X> ? 50 : 7;
int main() { printf("%d\n", value); }
