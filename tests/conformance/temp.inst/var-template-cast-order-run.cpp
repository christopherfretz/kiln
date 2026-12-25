//@ expect: run
//@ std: c++20
//@ skip(gcc): g++ 13, 14 and 16 instantiate the default arguments and the functions after all operands
// WP-5674: a C-style or functional cast whose operand is value-dependent makes
// its uses where the template is instantiated, not where it is defined: the
// operand first, then the default arguments and default member initializers of
// what the cast calls, then the function (clang 22 and 19; the order is
// unspecified, [basic.start.dynamic]/1). `static_cast`, a list and a cast of
// several arguments make those uses in the definition.
extern "C" int printf(const char *, ...);
inline int order[200], count;
template<int N> struct S { int id; S() : id(N) { order[count++] = N; } };
template<class T> T v = T();
#define V(N) v<S<N>>.id
#define D(N) (V(N) + 0 * (int)sizeof(T))
// Default argument N, constructor N + 1.
template<int N, class T> struct A { int a; A(int x, int y = V(N)) : a(x + y) { (void)V(N + 1); } };
template<int N, class T> struct Two { int a; Two(int x, int z, int y = V(N)) : a(x + y + z) { (void)V(N + 1); } };
template<int N, class T> struct Derived : A<N, T> { using A<N, T>::A; };
template<int N, class T> struct M { int a, b = V(N); };
template<int N> struct Any { int a; template<class X> Any(X x, int y = V(N)) : a((int)x + y) { (void)V(N + 1); } };
template<int N, class T> struct ToInt { int a; explicit operator int() const { return a + V(N); } };
template<class T> int c_style() { return ((A<2, int>)(D(1))).a; }
template<class T> int functional() { return A<5, int>(D(4)).a; }
template<class T> int then_another() { return A<8, int>(D(7)).a + V(10); }
template<class T> int after_another() { return V(11) + A<13, int>(D(12)).a; }
template<int N> int two(int a, int b) { return a + b; }
template<class T> int argument() { return two<0>(A<16, int>(D(15)).a, V(18)); }
template<class T> int reference() { return ((const A<20, int> &)(D(19))).a; }
template<class T> int inherited() { return Derived<23, int>(D(22)).a; }
template<class T> int constructor_template() { return Any<26>(D(25)).a; }
template<class T> int conversion() { return (int)ToInt<29, int>{D(28)}; }
template<class T> int cast_of_cast() { return A<33, int>(A<31, int>(D(30)).a).a; }
template<class T> int member() { return ((M<56, int>)(D(55))).b + V(57); }
template<class T, int K> int parameter() { return A<35, int>(K).a + V(37); }
// Not dependent, or not such a cast: the uses of the definition come first.
template<class T> int plain() { return A<39, int>(V(38)).a; }
template<class T> int named() { return static_cast<A<42, int>>(D(41)).a; }
template<class T> int list() { return A<45, int>{D(44)}.a; }
template<class T> int several() { return Two<48, int>(D(47), V(50)).a; }
// A cast that is not instantiated leaves the default argument to its next use,
// here one that the definition of `later` makes.
template<class T> int never() { return A<52, int>(D(51)).a; }
template<class T> int later() { return A<52, int>(V(54)).a; }
int main() {
  int sum = c_style<int>() + functional<int>() + then_another<int>() + after_another<int>() + argument<int>() +
            reference<int>() + inherited<int>() + constructor_template<int>() + conversion<int>() +
            cast_of_cast<int>() + parameter<int, 1>() + plain<int>() + named<int>() + list<int>() + several<int>() + later<int>() +
            member<int>();
  int want[] = {39, 42, 45, 48, 52, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 40, 41, 43, 44, 46, 47, 50, 49, 54, 53, 55, 56, 57};
  for (int i = 0; i < count; ++i)
    if (i >= 56 || order[i] != want[i]) return printf("%d is number %d\n", order[i], i), 1;
  return sum && count == 56 ? 0 : 2;
}
