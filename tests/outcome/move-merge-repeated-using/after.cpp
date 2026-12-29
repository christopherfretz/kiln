namespace o { inline int h(int v) { return v; } }
namespace acme {
using o::h;
int f() { return h(1); }
}
namespace acme {
using o::h;
int g() { return h(2); }
}
int main() { return acme::f() + acme::g() - 3; }
