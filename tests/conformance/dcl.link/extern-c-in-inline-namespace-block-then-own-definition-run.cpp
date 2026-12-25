//@ expect: run
//@ strict-diags
//@ stdout: 2 2 2 2
//@ stdout: 2 2
//@ stdout: 2 2
// [dcl.meaning.general]/3.5, [basic.link]/8: a block-scope declaration names the
// function or variable that its namespace defines after it, also where an inline
// namespace declares the same name. WP-6270.
extern "C" int printf(const char *, ...);

namespace a {
inline namespace i { int h(int); }
int g() { int h(int); return h(1); }
struct M { int m() { int h(int); return h(1); } };
template <class T> int k(T) { int h(int); return h(1); }
template int k(int);
int l() { return [] { int h(int); return h(1); }(); }
int h(int) { return 2; }
}  // namespace a

namespace b {
inline namespace i { extern "C" int hc(int); }
int g() { int hc(int); return hc(1); }
int l() { return [] { int hc(int); return hc(1); }(); }
int hc(int) { return 2; }
}  // namespace b

namespace c {
inline namespace i { extern int v; }
int g() { extern int v; return v; }
int l() { return [] { extern int v; return v; }(); }
int v = 2;
}  // namespace c

int main() {
  printf("%d %d %d %d\n", a::g(), a::M().m(), a::k(0), a::l());
  printf("%d %d\n", b::g(), b::l());
  printf("%d %d\n", c::g(), c::l());
}
