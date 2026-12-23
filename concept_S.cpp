struct S { static constexpr bool v = true; };
struct N { static constexpr bool v = false; };
template<class T> concept C = [](auto) { struct L { static constexpr bool f(int) requires (T::v) { return true; } static constexpr bool f(...) { return false; } }; return L::f(0); }(0);
template<C T> int d(T *);
template<class T> char d(const T *);
int a[sizeof(d((S *)nullptr))];
