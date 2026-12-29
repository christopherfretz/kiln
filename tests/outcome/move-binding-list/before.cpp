namespace legacy {
struct P { int x; int y; };
inline P source{1, 2};
auto [a, b] = source;
inline int f() { return 1; }
}
int use() { return legacy::a + legacy::b + legacy::f(); }
