namespace old {
template<class T> struct C {};
template<class T> struct C<T*> {};
inline int f() { return 1; }
}
int use() { return old::f(); }
