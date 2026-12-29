namespace o { inline int h(int v) { return v; } }
namespace legacy {
using o::h;
int f() { return h(1); }
}
namespace acme {
using o::h;
int g() { return h(2); }
}
int main() { return legacy::f() + acme::g() - 3; }
