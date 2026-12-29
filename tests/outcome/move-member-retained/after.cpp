namespace old {
template<class T> struct C {};
template<class T> struct C<T*> {};
}
namespace app {
inline int f() { return 1; }
}
int use() { return app::f(); }
