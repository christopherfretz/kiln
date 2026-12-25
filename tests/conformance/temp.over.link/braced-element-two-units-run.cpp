// [temp.over.link]/5: `C{C{x}}`, `C(C{x})` and `C{x}` are different tokens,
// so the templates of each pair are overloads, not one template defined
// twice, and have a name each (clang 19 and 22 agree): `tl 1C tl 1C x E E`
// for the first. It was the name of `C{x}` (WP-6087). Each unit takes the
// template it declares first; with one name for both, the linker would keep
// one of the two functions.
//@ expect: run
//@ args: -std=c++20 %{test_dir}/Inputs/braced-element-defs.cpp
//@ stdout: f 1 2
//@ stdout: g 1 2
//@ stdout: h 1 2
//@ stdout: k 1 2
//@ stdout: b 1 2
extern "C" int printf(const char *, ...);
#include "Inputs/braced-element.h"
DEFINE(f, C{C{SIZE}}, 1)
DEFINE(g, C{C{SIZE}}, 1)
DEFINE(h, C{(C{SIZE})}, 1)
DEFINE(k, C{C(SIZE)}, 1)
DEFINE_BOUND(b, C{C{SIZE}}, 1)
P mine[] = {f<int>, g<int>, h<int>, k<int>};
int my_bound = b(1);
DEFINE(f, C(C{SIZE}), 2)
DEFINE(g, C{SIZE}, 2)
DEFINE(h, C(C{SIZE}), 2)
DEFINE(k, C(C(SIZE)), 2)
DEFINE_BOUND(b, C(C{SIZE}), 2)
extern P others[4];
extern int other_bound;
int main() {
  for (int i = 0; i < 4; ++i)
    printf("%c %d %d\n", "fghk"[i], mine[i](0), others[i](0));
  printf("b %d %d\n", my_bound, other_bound);
}
