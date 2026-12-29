namespace acme { int i; }
namespace legacy {
static union { int i; float g; };
}
namespace acme {
inline int f() { return 1; }
}
