template <class T> T fn(T);
template <class T> using al = decltype(fn(T()));
constexpr int first = sizeof(al<short>);
