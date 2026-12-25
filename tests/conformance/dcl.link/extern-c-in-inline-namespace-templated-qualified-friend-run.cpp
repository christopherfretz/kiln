//@ expect: run
//@ strict-diags
//@ stdout: 1 2
// A friend of a templated class declares nothing in the namespace before the
// class is instantiated ([temp.inst]/4), so the qualified one is no declaration
// of `a`'s own: the friend of `R` declares `a::h`, not the C function that `i`
// declares. As in clang; GCC names the C function. WP-6270.
extern "C" int printf(const char *, ...);
namespace a {
extern "C" { int u() { int h(int); return h(1); } }
template <class T> struct S { friend int a::h(int); };
inline namespace i { extern "C" int h(int); }
struct R { friend int h(int); };
int w() { int h(int); return h(1); }
int h(int) { return 2; }
}  // namespace a
extern "C" int h(int) { return 1; }
int main() { printf("%d %d\n", a::u(), a::w()); }
