namespace acme {
inline int seen() { return 0; }
}
namespace legacy {
template<class T> struct W { W(T) {} };
inline int f() { return 1; }
}
int use() { legacy::W w(1); return legacy::f(); }
