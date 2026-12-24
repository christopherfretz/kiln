template <class U> struct S;
template <> struct S<T> { static constexpr int v = sizeof(T); };
