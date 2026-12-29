namespace app {
template<class T> struct C {};
template<class T> struct C<T*> {};
inline int f() { return 1; }
}
int use() { return app::f(); }
