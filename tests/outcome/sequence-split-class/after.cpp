namespace n {
struct C;
C d(C);
auto p = &d;
}
namespace n {
struct C { int a; };
}
