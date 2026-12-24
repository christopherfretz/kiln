// c++ -std=c++20 -pedantic-errors argument-of-concept-nothing-skipped.cpp && ./a.out   ->  expected: 7 with g++ 13, 14, 16.1; 50 with clang++ 19, 22
// Control: the concept has one operand, so nothing is skipped. Same answers: the skipped operand is not the cause.
extern "C" int printf(const char *, ...);
struct X { };
template <class T> struct Tag { friend constexpr auto probe(Tag); };
template <class T> struct Named { friend constexpr auto probe(Tag<T>) { return 1; } using type = int; };
template <class T> concept Instantiated = requires { probe(Tag<T>{}); };
template <class T> concept No = sizeof(T) == 77;
template <class T> concept Any = true;
template <class T, class U> concept Both = No<T>;
template <class T> requires Both<T, typename Named<T>::type> int f(T);
int f(...);
int use = sizeof(f(X{}));
// 7: nothing instantiated Named<X>. 50: Named<X> was instantiated.
constexpr int value = Instantiated<X> ? 50 : 7;
int main() { printf("%d\n", value); }
