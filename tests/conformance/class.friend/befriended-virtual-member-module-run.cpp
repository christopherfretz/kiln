// [class.friend]/1: a class of a module that befriends virtual member
// functions of another class has its own layout and properties in an
// importer, and so have the constants the module exports (WP-5993). Such a
// module has no declaration image ("a friend member function"): with
// `--bmi-image` too, its source is replayed.
//@ expect: run
//@ std: c++20
//@ module: bvm=Inputs/befriended-virtual-member.cppm
//@ stdout: 4 4 1 0 0 3 2 8 5
import bvm;
extern "C" int printf(const char *, ...);
struct D : P { int d; };
int main() {
  P p{3};
  A a{1}, b{2};
  a = b;
  D d{{4}, 5};
  printf("%d %d %d %d %d %d %d %d %d\n", (int)sizeof(P), size_p, assign_a, __is_polymorphic(P),
         __is_abstract(P), p.i, a.i, (int)sizeof(D), d.d);
}
