// Whether a constant in braces is narrowed decides which function is chosen.
constexpr int f();
#define LATE(T) __builtin_constant_p(f() + 0 * sizeof(T))
template <class T> auto g(int) -> decltype(char{(LATE(T) ? 1 : 300)});
template <class T> int g(...);
template <class T> auto h(int) -> decltype(int{LATE(T) ? 1l : 0x100000000l});
template <class T> char h(...);
template <class T> struct X {
  static int first, second;
};
template <class T> int X<T>::first = sizeof(g<T>(0));
template <class T> int X<T>::second = sizeof(h<T>(0));
int r = X<int>::first + X<int>::second;
constexpr int f() { return 7; }
int other = sizeof(h<int>(0));
int main() { return X<int>::first + X<int>::second; }
