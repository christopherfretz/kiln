// [namespace.udecl]/9 note 4, [temp.res.general]/1: a call of a class member
// in a template of the importing file. An imported module declares the member
// with a using-declaration before, and a default argument after it. In a
// template a member lookup takes the declaration the using-declaration named,
// so m(long) is called, as by clang 22 and 19; GCC 14 and 16.1 call
// m(int, int): open, WP-6484 and WP-6341 (WP-5941 pins it). Outside of
// templates the default argument is used; clang calls m(long) there too.
//@ expect: run
//@ std: c++20
//@ skip(clang): clang does not see the redeclaration's default argument
//@ module: redeclared_member=Inputs/redeclared-after-using-member.cppm
import redeclared_member;
template <class T> struct X : D {
  int through_this() { return this->m(0); }
  int unqualified() { return m(0); }
};
template <class T> int object(T) { return D().m(0); }
int main() {
  X<int> x;
  return x.through_this() == 2 && x.unqualified() == 2 && object(0) == 2 &&
                 D().m(0) == 5
             ? 0
             : 1;
}
