// [namespace.udecl]/9 note 4, [temp.res.general]/1: in a template of the
// importing file a call without a dependent name or argument takes the
// newest declaration written before it. What an imported module declares is
// written before all of the file's templates, so the default argument that
// the module's own redeclaration adds is used. GCC 14 and 16.1 agree; clang
// 22 and 19 keep the declaration the using-declaration named (WP-5941).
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
  return x.through_this() == 5 && x.unqualified() == 5 && object(0) == 5 ? 0
                                                                          : 1;
}
