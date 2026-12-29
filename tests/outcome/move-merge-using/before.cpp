namespace acme {
struct Ref { int v; };
template<class T> int isa(const T &) { return 1; }
inline int h(int) { return 2; }
}
namespace legacy {
using acme::Ref;
using acme::isa;
using acme::h;
inline int h(long) { return 3; }
inline int g(Ref r) { return r.v + isa(r) + h(0) + h(0L); }
}
int main() { return legacy::g(legacy::Ref{0}) - 6; }
