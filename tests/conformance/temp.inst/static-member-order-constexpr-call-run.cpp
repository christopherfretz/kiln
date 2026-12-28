// As static-member-order-default-template-arg-run.cpp, with the operand
// `sizeof(af<T>())` in a constexpr function that a constexpr variable
// template's initializer calls: the body `af<int>`, instantiated for its
// deduced return type, is what names `X<int>::m`. Reduced from real code
// (WP-5599).
//@ expect: run
//@ std: c++17
//@ exit: 56
int n = 0;
int next() { return ++n; }
template <class T> struct X { static const int m; };
template <class T> const int X<T>::m = next();
template <class T> auto af() { return X<T>::m; }
template <class T> constexpr int k() { return sizeof(af<T>()); }
template <class T> constexpr int kv = k<T>();
template <class T, int = sizeof(kv<T>)> int hit(int) { return 0; }
int r = hit<int>(0);
int a = next();
int q = X<long>::m;
int z = sizeof(af<int>());
int main() { return a * 100 + X<long>::m * 10 + X<int>::m; }
