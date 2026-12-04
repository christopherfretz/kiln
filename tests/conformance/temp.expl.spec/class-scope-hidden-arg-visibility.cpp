// [temp.expl.spec]/5 (WP-4138): visibility of out-of-line member definitions
// of a class-scope explicit specialization instantiated with a hidden template
// argument `H`. Direct members of `I<int>` and members of `OutN` stay hidden;
// out-of-line definitions of members of instantiated nested classes (`N`,
// `N::Deep`, `N::OutDeep`) honor their direct `visibility("default")`.
// Compared with clang's IR.
//@ expect: ir
//@ std: c++20
struct __attribute__((visibility("hidden"))) H {};
template <class T> struct O {
  template <class U> struct I {};
  template <> struct I<int> {
    static int sdm;
    int f();
    I();
    struct N {
      static int n;
      int g();
      N();
      __attribute__((visibility("default"))) static int n_in;
      __attribute__((visibility("default"))) int g_in();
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
__attribute__((visibility("default"))) O<H>::I<int>::I() = default;
__attribute__((visibility("default"))) int O<H>::I<int>::N::n = 3;
__attribute__((visibility("default"))) int O<H>::I<int>::N::g() { return 4; }
__attribute__((visibility("default"))) O<H>::I<int>::N::N() = default;
int O<H>::I<int>::N::n_in = 14;
int O<H>::I<int>::N::g_in() { return 15; }
__attribute__((visibility("default"))) int O<H>::I<int>::N::Deep::d = 5;
__attribute__((visibility("default"))) int O<H>::I<int>::N::Deep::h() { return 6; }
__attribute__((visibility("default"))) int O<H>::I<int>::OutN::on = 7;
__attribute__((visibility("default"))) int O<H>::I<int>::OutN::og() { return 8; }
int O<H>::I<int>::N::OutDeep::od = 9;
void O<H>::I<int>::N::OutDeep::vf() {}

template <class T> struct X {};
template <> struct X<H> {
  static int xs;
  int xf();
  struct XN {
    static int xn;
    int xg();
  };
};
__attribute__((visibility("default"))) int X<H>::xs = 10;
__attribute__((visibility("default"))) int X<H>::xf() { return 11; }
__attribute__((visibility("default"))) int X<H>::XN::xn = 12;
__attribute__((visibility("default"))) int X<H>::XN::xg() { return 13; }
