namespace n {
struct C;
C d(C);
auto p = &d;
struct C { int a; };
}
