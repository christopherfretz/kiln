// [dcl.link]/6-7 (WP-3936, WP-3923): block-scope `extern` declarations inside
// `extern "C"` (member functions, lambdas, lambdas inside member functions,
// generic-lambda instantiations, differing parameter names, in either order)
// chain with their C-linkage namesake in another namespace; a non-`extern "C"`
// block-scope declaration in another namespace stays a separate C++ function.
//@ expect: run
//@ strict-diags
//@ exit: 0

namespace a { extern "C" int f(double x) { return (int)x + 1; } }

extern "C" {
  struct S {
    int g() { extern int f(double y); return f(1.0); }
    int m() {
      auto ml = [] { extern int f(double z); return f(2.0); };
      return ml();
    }
  };
  int outer() {
    auto lam = [] { extern int f(double); return f(3.0); };
    auto glam = [](auto v) { extern int f(decltype(v)); return f(v); };
    return lam() + glam(4.0);
  }
}

// Reverse order: lambda inside `extern "C"` first, namespace-scope def second.
extern "C" {
  int rev_outer() {
    auto lam = [] { extern int rf(double); return rf(5.0); };
    return lam();
  }
}
namespace a2 { extern "C" int rf(double x) { return (int)x + 10; } }

// Lambda in namespace `n5` inside `extern "C"` (function + variable).
namespace n5 {
  extern "C" {
    int run() {
      auto lam = [] { extern int lfn(int); extern int lvar; return lfn(lvar); };
      return lam();
    }
  }
}
namespace other {
  extern "C" int lvar = 7;
  extern "C" int lfn(int x) { return x + 1; }
}

// Member of a class in an unnamed namespace inside `extern "C"` (var + fn).
extern "C" {
  namespace {
    struct US {
      int m() { extern int uv; extern int uf(int); return uf(uv); }
    };
  }
}
namespace ub {
  extern "C" int uv = 4;
  extern "C" int uf(int x) { return x + 2; }
}

// Control: block-scope declaration outside `extern "C"` stays a separate C++ function.
namespace b {
  int f(double x) { return (int)x + 100; }
  int h() { extern int f(double); return f(1.0); }
}

// Control: non-extern / static locals inside `extern "C"` stay unchained.
extern "C" {
  int locals() {
    static int f = 7;
    int rf = 8;
    return f + rf;
  }
}

int main() {
  S s;
  int r = s.g()       // 2
        + s.m()       // 3
        + outer()     // 4 + 5 = 9
        + rev_outer() // 15
        + n5::run()   // 8
        + US{}.m()    // 6
        + b::h()      // 101
        + locals();   // 15
  return r == (2 + 3 + 9 + 15 + 8 + 6 + 101 + 15) ? 0 : 1;
}
