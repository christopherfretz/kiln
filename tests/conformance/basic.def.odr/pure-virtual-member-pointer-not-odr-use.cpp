// [basic.def.odr]/4, [temp.inst]/5: an expression that forms a pointer to
// member does not name a pure virtual function, so `&B<int>::f` does not
// odr-use it and the definition of `B<int>::f` is not instantiated (its
// body would not compile). A call through the pointer dispatches
// virtually to `D::f`. The same holds for `&B<int>::f` as a template
// argument, and for the non-dependent `&B<int>::f` and `b.f()` of a
// function template, which its instantiation reuses. kiln instantiated
// it (spec/abi.md "Emission query", the USED contract).
//@ expect: run
template <class T> struct B {
  virtual int f() = 0;
  virtual int g(int) = 0;
  virtual int g(long) = 0;
  virtual ~B() {}
};
template <class T> int B<T>::f() { return T::missing; }
template <class T> int B<T>::g(int) { return T::missing; }
template <class T> int B<T>::g(long) { return T::missing; }
struct D : B<int> {
  int f() override { return 1; }
  int g(int) override { return 2; }
  int g(long) override { return 3; }
};
template <int (B<int>::*P)()> int call(B<int> &b) { return (b.*P)(); }
template <class T> int reuse(B<int> &b, T) {
  int (B<int>::*p)() = &B<int>::f;
  return (b.*p)() + b.f();
}
int main() {
  int (B<int>::*p)() = &B<int>::f;
  int (B<int>::*q)(int) = &B<int>::g;
  auto r = static_cast<int (B<int>::*)(long)>(&B<int>::g);
  D d;
  B<int> &b = d;
  if ((b.*p)() != 1 || (b.*q)(0) != 2 || (b.*r)(0L) != 3)
    return 1;
  return call<&B<int>::f>(b) == 1 && reuse(b, 0) == 2 ? 0 : 2;
}
