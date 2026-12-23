struct S { static constexpr bool v = true; };
struct N { static constexpr bool v = false; };
template<class T> struct P { static constexpr int n = 1; };
template<class T> requires ([](auto) { struct L { static constexpr bool f(int) requires (T::v) { return true; } static constexpr bool f(...) { return false; } }; return L::f(0); }(0)) struct P<T> { static constexpr int n = 4; };
template<class T> char (&d(T *))[P<T>::n];
template<class T> char d(const T *);
int a[sizeof(d((S *)nullptr))];
