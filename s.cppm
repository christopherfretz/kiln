export module m;
template <class T> struct K { static void f(); static int g(int); };
template <class T> __attribute__((unavailable)) void K<T>::f() {}
template <class T> int K<T>::g(int i) __attribute__((diagnose_if(true, "no", "error"))) { return i; }
template <class T, class = void> struct F { static constexpr int v = 2; };
template <class T> struct F<T, decltype(K<T>::f())> { static constexpr int v = 1; };
template <class T, class = int> struct G { static constexpr int v = 2; };
template <class T> struct G<T, decltype(K<T>::g(1))> { static constexpr int v = 1; };
export constexpr int by_unavailable = F<int>::v;
export constexpr int by_diagnose_if = G<int>::v;
export constexpr int by_alignment = 3;
