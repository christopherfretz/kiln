namespace n {
struct C;
int d(C&);
int a(C& c) { return d(c); }
}
namespace n {
struct C { int a; };
}
