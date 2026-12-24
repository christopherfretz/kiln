// [dcl.link]/6: an extern "C" function or variable declared in an inline
// namespace, after a block outside the enclosing namespace declared it first; a
// block-scope declaration in a function template of the enclosing namespace
// redeclares it, as in clang. GCC 14 and 16.1 declare the enclosing namespace's
// own function or variable instead. WP-6270.
//@ expect: run
//@ strict-diags
//@ stdout: 1 2
extern "C" int printf(const char *, ...);
extern "C" void f() { int h(int); extern int v; }
namespace a {
inline namespace i { extern "C" int h(int), v; }
template <class T> int fn(T) { int h(int); return h(0); }
template <class T> int var(T) { extern int v; return v; }
}
extern "C" { int h(int) { return 1; } int v = 2; }
int main() { printf("%d %d\n", a::fn(0), a::var(0)); }
