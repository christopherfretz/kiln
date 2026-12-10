template <class T, T v> struct IC { static constexpr T value = v; };
template <class T> T &&declval() noexcept;
void probe(int) noexcept; void probe(long);
template <class T> struct Inner { template <class U = T> Inner() noexcept(noexcept(probe(declval<U>()))); };
template <class T> struct W { Inner<T> m; };
template <class T> struct S { T a[4]; };
