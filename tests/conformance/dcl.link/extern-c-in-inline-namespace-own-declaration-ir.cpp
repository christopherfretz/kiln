//@ expect: ir
// [dcl.meaning.general]/3.5, [dcl.link]/6: namespace a declares its own
// h(int) before the only use in a template. The block-scope declaration in the
// template redeclares the inline namespace's extern "C" function all the same
// (the call is to h), the one in the plain function a's own (_ZN1a1hEi). g++
// calls a's own in both, which is the standard's answer. WP-6270.
namespace a {
inline namespace i {
extern "C" void f() { int h(int); }
extern "C" int h(int);
}  // namespace i
int h(int);
int g() {
  int h(int);
  return h(1);
}
template <class T>
int k(T) {
  int h(int);
  return h(1);
}
template int k(int);
}  // namespace a
