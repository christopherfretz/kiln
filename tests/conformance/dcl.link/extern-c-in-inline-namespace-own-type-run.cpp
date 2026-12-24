// [dcl.meaning.general]/3.5: a block-scope declaration in a template redeclares
// the namespace's own function if the inline namespace's extern "C" one, which
// a template otherwise redeclares, has another type. g++ agrees. WP-6270.
//@ expect: run
//@ stdout: 2
//@ stdout: 2
//@ stdout: 2
//@ skip(clang): clang redeclares the inline namespace's function in the instantiation, and rejects the type
extern "C" int printf(const char *, ...);
namespace a {
inline namespace i { extern "C" void f1() { int h1(int); } extern "C" int h1(int); }
long h1(int);
template <class T> long k(T) { long h1(int); return h1(1); }
template <class T> long d(T) { long h1(T); return h1(1); }
long h1(int) { return 2; }
}  // namespace a
namespace b {
inline namespace i { extern "C" void f2() { int h2(int); } extern "C" int h2(int); }
int h2(int) noexcept;
template <class T> int k(T) { int h2(int) noexcept; return h2(1); }
int h2(int) noexcept { return 2; }
}  // namespace b
extern "C" int h1(int) { return 1; }
extern "C" int h2(int) { return 1; }
int main() { printf("%ld\n%ld\n%d\n", a::k(1), a::d(1), b::k(1)); }
