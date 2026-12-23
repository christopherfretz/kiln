export module m;
export template <class T> struct K { static void f(); static int g(int); static const int m; };
template <class T> __attribute__((unavailable)) void K<T>::f() {}
template <class T> int K<T>::g(int i) __attribute__((diagnose_if(true, "no", "error"))) { return i; }
template <class T> alignas(32) const int K<T>::m = 3;
export template <class T> concept has_f = requires { K<T>::f(); };
export template <class T> concept has_g = requires { K<T>::g(1); };
export constexpr int by_unavailable = has_f<int> ? 1 : 2;
export constexpr int by_diagnose_if = has_g<int> ? 1 : 2;
export constexpr int by_alignment = K<int>::m * 1000 + __alignof__(K<int>::m);
