// [class.abstract]/2, [over.match.list]: a mem-initializer `Z{1}` whose class
// has an initializer-list constructor that is not viable makes the base
// subobject all the same: the class may be abstract, and its virtual base is
// made once, by the complete object. What the overload resolution itself forms
// (`Abs<T>(1)`) is an object of its own, so an abstract class fails there.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: V Z D 2
#include <initializer_list>
extern "C" int printf(const char *, ...);
struct V { V() { printf("V "); } };
struct Z : virtual V {
  Z(std::initializer_list<char *>);
  Z(int) { printf("Z "); }
  virtual void f() = 0;
};
struct D : Z {
  D() : Z{1} { printf("D "); }
  void f() {}
};
template <class T> struct Abs { Abs(int); virtual void f() = 0; };
struct B {
  int k;
  template <class T, class = decltype(Abs<T>(1))> B(std::initializer_list<T>) : k(1) {}
  B(int) : k(2) {}
};
struct E : B { E() : B{1} {} };
int main() {
  D d;
  printf("%d\n", E().k);
}
