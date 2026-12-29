namespace acme { int a; }
namespace legacy {
struct P { int x; int y; };
inline P source{1, 2};
auto [a, b] = source;
}
namespace acme {
inline int f() { return 1; }
}
