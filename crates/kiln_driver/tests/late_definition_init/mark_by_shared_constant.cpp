// A class whose constant asks about `f` is instantiated for one of two others
// and used again by the second, in both orders; and templates that need each
// other.
constexpr int f();
template <class T> struct Q { enum { v = __builtin_constant_p(f() + 0 * sizeof(T)) }; };
template <class T> struct A { enum { a = Q<T>::v }; };
template <class T> struct B { char b[Q<T>::v + 1]; };
template <class T> struct FromA { static int m; };
template <class T> struct FromB { static int m; };
template <class T> int FromA<T>::m = A<T>::a;
template <class T> int FromB<T>::m = sizeof(B<T>);
int a_first() { return FromA<int>::m + FromB<int>::m; }
int b_first() { return FromB<long>::m + FromA<long>::m; }

template <class T, int N> struct Odd;
template <class T, int N> struct Even { enum { v = Odd<T, N - 1>::v }; };
template <class T, int N> struct Odd { enum { v = Even<T, N - 1>::v }; };
template <class T> struct Even<T, 0> { enum { v = Q<T>::v }; };
template <class T> struct Down { static int even, odd; };
template <class T> int Down<T>::even = sizeof(char[Even<T, 8>::v + 1]);
template <class T> int Down<T>::odd = Odd<T, 9>::v;
int down() { return Down<char>::even + Down<char>::odd; }

template <class T, int N> constexpr int pong(int);
template <class T, int N> constexpr int ping(int n) { return n ? pong<T, N>(n - 1) : A<T>::a; }
template <class T, int N> constexpr int pong(int n) { return n ? ping<T, N>(n - 1) : N; }
template <class T> struct Around { static int m; };
template <class T> int Around<T>::m = ping<T, 5>(4);
int around() { return Around<short>::m; }
constexpr int f() { return 1; }
int main() { return a_first() * 1 + b_first() * 10 + down() * 50 + around() * 100 - 200; }
