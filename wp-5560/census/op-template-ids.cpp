using info = decltype(^^int);
struct S { };
template<class T> struct CT { }; template<class T> using AT = T; template<class T> constexpr int vt = 1; template<class T> int ft(T); template<class T> int ft(T*);
template<class T> int gt(); template<class T> concept C = true; template<class T> S operator+(S, T);
constexpr info a1 = ^^AT<S>;      AT<S> c1;
constexpr info a2 = ^^vt<S>;      int c2 = vt<S>;
constexpr info a3 = ^^gt<S>;      auto c3 = &gt<S>;
constexpr info a4 = ^^operator+<int>; S (*c4)(S, int) = &operator+<int>;
constexpr info a5 = ^^::gt<S>;    auto c5 = &::gt<S>;
