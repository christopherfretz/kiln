template <class T> extern const T v;
int g() { return v<int>; }
template <class T> const T v = 1;
