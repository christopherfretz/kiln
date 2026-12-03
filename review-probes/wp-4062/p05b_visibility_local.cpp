struct O {
  void f() {
#pragma GCC visibility push(hidden)
    struct Loc { void m() {} };
    Loc{}.m();
  }
  void g() {
    struct Loc2 { void m() {} };
    Loc2{}.m();
  }
};
#pragma GCC visibility pop
void use(O &o) { o.f(); o.g(); }
struct O2 {
  void f() {
#pragma GCC visibility push(hidden)
  }
  void g() {
    struct Loc3 { void m() {} };
    Loc3{}.m();
    auto l = [] { return 1; };
    l();
  }
  void h() { }
};
void use2(O2 &o) { o.f(); o.g(); o.h(); }
#pragma GCC visibility pop
template <class T> struct TV {
  void f() {
#pragma GCC visibility push(protected)
  }
  void g() { struct L { void m() {} }; L{}.m(); }
};
template struct TV<int>;
#pragma GCC visibility pop
