// [temp.deduct.general]/7, [expr.const]/21: `char{five<T>()}` in a
// candidate's signature narrows a constant, which is not an error, so the
// first candidate is viable and better. Reduced from real code (WP-5599).
//@ expect: run
//@ std: c++17
//@ exit: 21
template <class T> constexpr int five() { return 5; }
template <class T> auto f(int) -> decltype(char{five<T>()}, 1) { return 1; }
template <class T> int f(long) { return 2; }
template <class T> constexpr int big() { return 600; }
template <class T> auto g(int) -> decltype(char{big<T>()}, 1) { return 1; }
template <class T> int g(long) { return 2; }
int main() { return g<int>(0) * 10 + f<int>(0); }
