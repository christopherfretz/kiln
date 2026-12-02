template <class T> struct Traits {};
#define TRAITS_FOR(T) template <> struct Traits<T> { enum { value = 1 }; };
TRAITS_FOR(int)
#define POSITIVE(NAME) \
  inline bool NAME(int a) { bool r = false; [&r, &a] { r = a > 0; }(); return r; }
POSITIVE(positive_in_header)
