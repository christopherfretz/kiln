namespace acme { inline int seen() { return 0; } }
namespace legacy {
template<class T> struct W { friend bool operator==(W, W) { return true; } };
}
namespace acme {
struct S { int x; };
inline bool operator==(S a, S b) { return a.x == b.x; }
}
bool use(acme::S a) { return a == a; }
