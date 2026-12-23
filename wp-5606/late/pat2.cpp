template <class T> struct X { using type = T; };
template <class T> int a() { constexpr typename X<T>::type v = __builtin_is_constant_evaluated() ? 1 : 2; return v; }
template <class T> int b() { const typename X<T>::type v = __builtin_is_constant_evaluated() ? 10 : 20; const int *p = &v; return *p; }
template <class T> int c() { constexpr typename X<T>::type v = __builtin_is_constant_evaluated() ? 30 : 60; const int *p = &v; return *p; }
int main() { return a<int>() + b<int>() + c<int>(); }
