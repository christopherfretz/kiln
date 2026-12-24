// c++ -std=c++20 -pedantic-errors namespace-scope-control-b.cpp && ./a.out   ->  expected: 7 with all five compilers
// Control: a function template at namespace scope. No<T> is false. Twin with the friend.
extern "C" int printf(const char *, ...);
struct X { };
struct Y { };
template <class T> struct Tag { friend constexpr auto probe(Tag); };
template <class T> struct Named { friend constexpr auto probe(Tag<T>) { return 1; } int member; };
template <class T> concept Instantiated = requires { probe(Tag<T>{}); };
template <class T> concept No = sizeof(T) == 77;
template <class T> requires No<T> && (sizeof(Named<T>) > 0) int f(T);
int f(...);
int use = sizeof(f(X{}));
// 7: nothing instantiated Named<X>. 50: the operand behind the false conjunct was instantiated.
constexpr int value = Instantiated<X> ? 50 : 7;
int main() { printf("%d\n", value); }
