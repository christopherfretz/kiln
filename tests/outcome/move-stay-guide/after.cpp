namespace acme {
inline int f() { return 1; }
inline int seen() { return 0; }
}
namespace legacy {
template<class T> struct W { W(T) {} };
}
int use() { legacy::W w(1); return acme::f(); }
