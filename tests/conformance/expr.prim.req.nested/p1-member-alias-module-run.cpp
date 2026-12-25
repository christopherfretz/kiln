// [temp.mem], [temp.over.link]/5, [expr.prim.req.nested]: a member function
// template on a member alias template whose requirement names the class's
// parameter and its own has one name in the unit that calls it and in the one
// that defines it, also when the class is read from a module (WP-6495).
//@ expect: run
//@ std: c++20
//@ module: member_alias=Inputs/member_alias.cppm
//@ stdout: 101111 001000 001011 001000
//@ unit: Inputs/member-alias-other.cpp
//@ skip(clang): clang 19 cannot mangle the requirements that wait
import member_alias;
extern "C" int printf(const char *, ...);
template <class T, class U> void show(U u) {
  printf("%d%d%d", M<T>::front(u).v, M<T>::skip(u).v, M<T>::rest(u).v);
  printf("%d%d%d", M<T>::behind(u).v, M<T>::call(u).v, M<T>::wait(u).v);
}
int main() {
  show<X>(1), printf(" "), show<X>('a'), printf(" "), show<int>(1), printf(" "), show<int>('a');
  printf("\n");
}
