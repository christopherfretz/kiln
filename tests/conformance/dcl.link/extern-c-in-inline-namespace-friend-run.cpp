//@ expect: run
//@ strict-diags
//@ stdout: 2 2
//@ stdout: 2
//@ stdout: 2
//@ stdout: 2 2
//@ stdout: 2 2
// [class.friend]/11, [namespace.memdef]/3: an unqualified friend declares a
// member of the innermost enclosing namespace, never the function of an inline
// namespace of it, whichever block-scope declaration in the namespace redeclared
// that one before. The later declarations of the namespace follow it. WP-6270.
extern "C" int printf(const char *, ...);

namespace a0 {  // after a use in a template
inline namespace i { extern "C" void f0() { int h0(int); } extern "C" int h0(int); }
template <class T> int k(T) { int h0(int); return h0(1); }
template int k(int);
struct S { friend int h0(int) { return 2; } };
int g() { int h0(int); return h0(1); }
struct M { int m() { int h0(int); return h0(1); } };
}  // namespace a0
extern "C" int h0(int) { return 1; }

namespace a1 {  // the friend has access
inline namespace i { extern "C" void f1() { int h1(int); } extern "C" int h1(int); }
int k() { return [](auto) { int h1(int); return h1(1); }(0); }
class S { int x = 2; friend int h1(int); };
int h1(int) { return S().x; }
int g() { int h1(int); return h1(1); }
}  // namespace a1
extern "C" int h1(int) { return 1; }

namespace a2 {  // no block in the inline namespace, a use in a plain function
inline namespace i { extern "C" int h2(int); }
int k() { int h2(int); return h2(1); }
struct S { friend int h2(int); };
int g() { int h2(int); return h2(1); }
int h2(int) { return 2; }
}  // namespace a2
extern "C" int h2(int) { return 1; }

namespace a3 {  // C++ linkage
inline namespace i { int h3(int); }
int k() { int h3(int); return h3(1); }
struct S { friend int h3(int); };
int g() { int h3(int); return h3(1); }
int g2() { return [] { int h3(int); return h3(1); }(); }
}  // namespace a3
int a3::i::h3(int) { return 1; }
namespace a3 { int h3(int) { return 2; } }

namespace a4 {  // a friend of a class template
inline namespace i { extern "C" int h4(int); }
template <class T> int k(T) { int h4(int); return h4(1); }
template int k(int);
template <class T> struct S { friend int h4(int); };
template struct S<int>;
int g() { int h4(int); return h4(1); }
int g2() { int h4(int); return h4(2); }
int h4(int) { return 2; }
}  // namespace a4
extern "C" int h4(int) { return 1; }

int main() {
  printf("%d %d\n", a0::g(), a0::M().m());
  printf("%d\n", a1::g());
  printf("%d\n", a2::g());
  printf("%d %d\n", a3::g(), a3::g2());
  printf("%d %d\n", a4::g(), a4::g2());
}
