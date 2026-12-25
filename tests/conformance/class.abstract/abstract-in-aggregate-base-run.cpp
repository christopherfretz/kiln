// [class.abstract]/3, [class.base.init]/7: an aggregate base has no constructor
// call of its own, so what the conversion of its first element makes is a
// complete object. The conversion function template needs an object of the
// abstract class A and is no candidate; the other function gives 2. kiln took
// the template, silently (WP-5869).
//@ std: c++14
//@ expect: run
//@ stdout: 2 2 2 2
extern "C" int printf(const char *, ...);
struct A { A(int); virtual void f() = 0; };
struct C {
  template <class T, class = decltype(A(T(1)))> operator T() const { return 1; }
  operator short() const { return 2; }
};
struct B { int k; };
struct Array { int k[2]; };
struct Base : B { Base(C c) : B{c} {} };
struct VirtualBase : virtual B { VirtualBase(C c) : B{c} {} };
struct ArrayBase : Array { ArrayBase(C c) : Array{{c, c}} {} };
template <class T> struct Dependent : T { Dependent(C c) : T{c} {} };
int main() {
  C c;
  printf("%d %d %d %d\n", Base(c).k, VirtualBase(c).k, ArrayBase(c).k[0], Dependent<B>(c).k);
}
