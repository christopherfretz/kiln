namespace o {
inline int h(int v) { return v; }
struct S;
}
namespace acme {
using o::h;
using o::h;
using o::S;
int g(S *) { return h(2); }
}
namespace legacy {
using o::h;
using o::S;
int f(S *) { return h(1); }
}
int main() { return legacy::f(nullptr) + acme::g(nullptr) - 3; }
