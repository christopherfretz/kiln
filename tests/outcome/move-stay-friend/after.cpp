namespace acme {
inline int f() { return 1; }
inline int seen() { return 0; }
}
namespace legacy {
struct S { friend int hid(S) { return 1; } };
}
int use() { return acme::f(); }
