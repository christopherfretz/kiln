//@ expect: run
//@ strict-diags
//@ skip(clang): clang rejects each definition: "redefinition as different kind of symbol"
//@ stdout: 1 2
//@ stdout: 2 2
//@ stdout: 2 1
//@ stdout: 2 1
//@ stdout: 1 2
// [basic.link]/8, [dcl.link]/6: the inline namespace's extern "C" variable and the
// namespace's own are two. A member template that declares the variable in a
// block stands before the namespace's own definition and is instantiated after
// it: it reads the namespace's own (2), a template instantiated before it the
// extern "C" one (1). g++ accepts these too, and reads 2 everywhere
// (docs/status/deviations.md). WP-6270.
extern "C" int printf(const char *, ...);

namespace a0 {
inline namespace i { extern "C" void f0() { extern int v0; } extern "C" { int v0 = 1; } }
template <class T> int k1(T) { extern int v0; return v0; } template int k1(int);
struct M1 { template <class T> int m(T) { extern int v0; return v0; } };
int v0 = 2;
}  // namespace a0

namespace a1 {
inline namespace i { extern "C" void f1() { extern int v1; } extern "C" { int v1 = 1; } }
struct M1 { template <class T> int m(T) { extern int v1; return v1; } };
int g1() { extern int v1; return v1; }
int v1 = 2;
}  // namespace a1

namespace a2 {
inline namespace i { extern "C" void f2() { extern int v2; } extern "C" { int v2 = 1; } }
struct M1 { template <class T> int m(T) { extern int v2; return v2; } };
template <class T> int k1(T) { extern int v2; return v2; } template int k1(int);
int v2 = 2;
}  // namespace a2

namespace a3 {
inline namespace i { extern "C" void f3() { extern int v3; } extern "C" { int v3 = 1; } }
struct M1 { template <class T> int m(T) { extern int v3; return v3; } };
int l1() { return [](auto) { extern int v3; return v3; }(0); }
int v3 = 2;
}  // namespace a3

namespace a4 {
inline namespace i { extern "C" void f4() { extern int v4; } extern "C" { int v4 = 1; } }
int l1() { return [](auto) { extern int v4; return v4; }(0); }
struct M1 { template <class T> int m(T) { extern int v4; return v4; } };
int v4 = 2;
}  // namespace a4

int main() {
  printf("%d %d\n", a0::k1(0), a0::M1().m(0));
  printf("%d %d\n", a1::M1().m(0), a1::g1());
  printf("%d %d\n", a2::M1().m(0), a2::k1(0));
  printf("%d %d\n", a3::M1().m(0), a3::l1());
  printf("%d %d\n", a4::l1(), a4::M1().m(0));
}
