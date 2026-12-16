namespace legacy {
template<class T> struct R { static int k() { return 7; } static int g(); };
template<class T> inline int R<T>::g() { return 8; }
extern template struct R<int>;
int u() { return R<int>::k() + R<int>::g(); }
void f() = delete;
}
