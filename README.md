Probe programs for WP-5589 (record of instantiated variable definitions). Not for merging.
All run with -std=c++20; a program's exit code encodes the start-up order (see its main).

client/<name>/{pre,post}/m.cpp with dep/d.h (compile with -I dep): the edited program (post)
differs from the original (pre) only in the namespace of E. Exit codes pre -> post:
  swap, swap_dep   clang 18 -> 33     g++ 18 -> 33     kiln 18 -> 33
  cross, cross_dep clang 45 -> 45     g++ 30 -> 45     kiln 45 -> 45
  sa_cross         clang 193 -> 193   g++ 115 -> 130   kiln 193 -> 193
  grain            clang 193 -> 193   g++ 115 -> 193   kiln 193 -> 112
Acceptance: for each of the six the dump of pre and of post must DIFFER (order or anchor).

review/: the design review's programs; TABLE.md has clang / g++ / kiln exit codes at main 2f67609a4.
review/mod/: module interface + importer (clang 22 exits 30, kiln 39).

coord/ (printed order of initialization, clang 19 = clang 22 = kiln first, g++ 14 second):
  ob.cpp  reopened namespace, static_assert in N's second block:
          clang a=1 b=2 m=4 c=3      g++ a=1 b=2 m=3 c=4   (m after b: the AFTER fallback is unit-wide)
  q1.cpp  static_assert after a nested class's static member:
          clang p=1 q=2 m=4 r=3      g++ p=1 q=2 m=3 r=4   (m after B::q: nested classes count)
  q2.cpp  explicit instantiation of the class and of the variable between ordinary inline variables:
          all four a=1 Xint=2 b=3 Xlong=4 c=5              (ordered at the directive)
