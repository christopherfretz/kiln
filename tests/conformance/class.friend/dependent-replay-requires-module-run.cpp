// [expr.prim.req.general]/5, [class.friend]/1: a requires-expression over a private
// constructor (R) or a private member (S) is true in the befriended specialization
// only, for a template of a module as for the same text in this file.
// The text is written out here because kiln loses names of a file that the module
// and the importer both include when the importer includes it inside a namespace.
//@ expect: run
//@ skip(clang): clang 22 and 19 find it true in every specialization of a module's template
//@ std: c++20
//@ module: drr=Inputs/dependent-replay-requires.cppm
//@ stdout: 4 4 4 1 1 1 4 4 4 1 1 1 4 4 4 1 1 1 4 4 4 1 1 1 end
import drr;
extern "C" int printf(const char *, ...);
namespace text {
template <class Z> struct R;
template <class Z> struct S;
class C {
  C(int) {}
  static constexpr int p = 1;
  friend struct R<int>;
  friend struct S<int>;

public:
  C();
};
template <class Z> struct R {
  static constexpr int v = requires { C(1); } ? 4 : 1;
  static int f() { return requires { C(1); } ? 4 : 1; }
  static int g(int) requires requires { C(1); };
  static char g(...);
};
template <class Z> struct S {
  static constexpr int v = requires { C::p; } ? 4 : 1;
  static int f() { return requires { C::p; } ? 4 : 1; }
  static int g(int) requires requires { C::p; };
  static char g(...);
};
}
template <class Friend, class Other> void print() {
  printf("%d %d %d %d %d %d ", Friend::v, Friend::f(), int(sizeof(Friend::g(1))), Other::v,
         Other::f(), int(sizeof(Other::g(1))));
}
int main() {
  print<R<int>, R<long>>();
  print<S<int>, S<long>>();
  print<text::R<int>, text::R<long>>();
  print<text::S<int>, text::S<long>>();
  printf("end\n");
}
