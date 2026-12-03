// [temp.expl.spec]/5 (WP-4138): same as class-scope-hidden-arg-visibility.cpp
// under `-fvisibility=hidden`. Compared with clang's IR.
//@ expect: ir
//@ std: c++20
//@ args: -fvisibility=hidden
struct __attribute__((visibility("hidden"))) H {};
template <class T> struct O {
  template <class U> struct I {};
  template <> struct I<int> {
    static int sdm;
    int f();
    struct N {
      static int n;
      int g();
      struct Deep {
        static int d;
        int h();
      };
      struct OutDeep;
    };
    struct OutN;
  };
};
struct O<H>::I<int>::OutN {
  static int on;
  int og();
};
struct __attribute__((visibility("default"))) O<H>::I<int>::N::OutDeep {
  static int od;
  virtual void vf();
};
__attribute__((visibility("default"))) int O<H>::I<int>::sdm = 1;
__attribute__((visibility("default"))) int O<H>::I<int>::f() { return 2; }
__attribute__((visibility("default"))) int O<H>::I<int>::N::n = 3;
__attribute__((visibility("default"))) int O<H>::I<int>::N::g() { return 4; }
__attribute__((visibility("default"))) int O<H>::I<int>::N::Deep::d = 5;
__attribute__((visibility("default"))) int O<H>::I<int>::N::Deep::h() { return 6; }
__attribute__((visibility("default"))) int O<H>::I<int>::OutN::on = 7;
__attribute__((visibility("default"))) int O<H>::I<int>::OutN::og() { return 8; }
int O<H>::I<int>::N::OutDeep::od = 9;
void O<H>::I<int>::N::OutDeep::vf() {}
