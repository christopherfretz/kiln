struct S { static constexpr bool v = true; };
struct N { static constexpr bool v = false; };
template<class T, bool B = [](auto) { struct L { static constexpr bool f(int) requires (T::v) { return true; } static constexpr bool f(...) { return false; } }; return L::f(0); }(0)> char (&d(T *))[B + 1];
template<class T> char d(const T *);
int a[sizeof(d((N *)nullptr))];
