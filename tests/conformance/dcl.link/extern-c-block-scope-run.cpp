// [dcl.link]/4, /6 (WP-3923): block-scope `extern` variables and block-scope
// function declarations inside `extern "C"` have C language linkage and chain
// with `extern "C"` declarations in other namespaces in either order. Local
// variables without `extern` and block-scope `extern` outside `extern "C"` do
// not chain (controls).
//@ expect: run
//@ strict-diags
//@ exit: 0
namespace a { extern "C" { struct S { int m() { extern int cv; return cv; } }; } }
namespace b { extern "C" int cv = 1; }

namespace b2 { extern "C" int cv2 = 2; }
namespace a2 { extern "C" { struct S2 { int m() { extern int cv2; return cv2; } }; } }

namespace a3 {
  extern "C" {
    int g() {
      extern int cv3;
      extern int cf(int);
      int cf2(int);
      return cv3 + cf(10) + cf2(20);
    }
    struct S3 {
      int m() {
        extern int cf3(int);
        return cf3(30);
      }
    };
    int locals() {
      static int cv = 99;
      int cv2 = 88;
      return cv + cv2;
    }
  }
}
namespace b3 {
  extern "C" int cv3 = 3;
  extern "C" int cf(int x) { return x + 1; }
  extern "C" int cf2(int x) { return x + 2; }
  extern "C" int cf3(int x) { return x + 3; }
}

namespace b4 { extern "C" int cf4(int x) { return x + 4; } }
namespace a4 { extern "C" { struct S4 { int m() { extern int cf4(int); return cf4(40); } }; } }

// Control: block-scope `extern` without C language linkage stays in its own namespace.
namespace nc_a { struct S { int m() { extern int non_c; return non_c; } }; int non_c = 77; }
namespace nc_b { int non_c = 2; }

int main() {
  int r = a::S{}.m()
        + a2::S2{}.m()
        + a3::g()
        + a3::S3{}.m()
        + a3::locals()
        + a4::S4{}.m()
        + nc_a::S{}.m();
  return r == (1 + 2 + (3 + 11 + 22) + 33 + (99 + 88) + 44 + 77) ? 0 : 1;
}
