// [cpp.pragma], [class.mem.general]/7: IR parity with clang for deferred vs
// eager pragmas inside complete-class contexts (WP-4062):
// - deferred: GCC visibility, clang attribute, weak, redefine_extname, clang fp,
//   loop hints;
// - eager (matching clang's PragmaClangSectionHandler): clang section.
//@ expect: ir
//@ std: c++20

// 1. `#pragma GCC visibility` is deferred until late-parse.
struct VisO {
  void f() {
#pragma GCC visibility push(hidden)
  }
  static void inside();
};
void VisO::inside() {}
void vis_outside() {}
#pragma GCC visibility pop

// 2. `#pragma clang attribute` is deferred until late-parse.
struct AttrO {
  void f() {
#pragma clang attribute push(__attribute__((noinline)), apply_to = function)
  }
  static void inside();
};
void AttrO::inside() {}
void attr_outside() {}
#pragma clang attribute pop

// 3. `#pragma clang section` is EAGER (applies during lexing/buffering of f()).
struct SecO {
  void f() {
#pragma clang section data="mysec"
  }
  static inline int inside_var = 1;
#pragma clang section data=""
};
int sec_outside_var = 2;

// 4. `#pragma weak` and `#pragma redefine_extname` are deferred until late-parse.
extern "C" {
struct SymO {
  void f() {
#pragma weak late_weak_fn
#pragma redefine_extname late_redef_fn late_redef_renamed
  }
};
void late_weak_fn() {}
void late_redef_fn();
}

// 5. FP and loop-hint pragmas inside member bodies stay attached to their body.
struct FpLoopO {
  float fp_reassoc(float a, float b, float c) {
#pragma clang fp reassociate(on)
    return a + b + c;
  }
  float fp_plain(float a, float b, float c) {
    return a + b + c;
  }
  int looped(int n) {
    int s = 0;
#pragma clang loop unroll_count(4)
    for (int i = 0; i < n; ++i)
      s += i;
    return s;
  }
};

int use_all(FpLoopO &o, float a, float b, float c, int n) {
  late_redef_fn();
  return SecO::inside_var + sec_outside_var + (int)(o.fp_reassoc(a, b, c) + o.fp_plain(a, b, c)) +
         o.looped(n);
}
