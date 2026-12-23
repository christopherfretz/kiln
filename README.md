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

client/ctl: the control pair (clang 45 -> 45, g++ 30 -> 30): the dumps of pre and post must be EQUAL
after mapping the renamed names.

client2/<name>/{pre,post}/m.cpp with dep/d.h: more pairs; exit codes pre -> post. Where a compiler's
code changes, the dumps of pre and post must differ in what that compiler's order is derived from
(anchor for g++; list order, or the IF_USED flag, for clang); where neither changes (da_sizeof_*,
nested_body, right_gap, expl_extern) a difference is allowed but must be explained.
  da_<shape>_<kind>: a declaration naming the variable moves across the ordinary variable a
    (defarg: default argument; nsdmi: default member initializer; body: function body; sizeof:
    unevaluated control; only: nothing else names the variable; N static inline member of a class
    template, V variable template).
  dc_<shape>: vt<1> named first in an unused default argument / default member initializer, then in h;
    vt<2> in f; post exchanges f and h.
  oocdef: an out-of-class member function definition moves across a. nested_sa: a static_assert moves
    across a nested class with an inline static member. nested_body: control. right_gap: control.
  expl_move_*: an explicit instantiation moves across a. expl_cand_*: a candidate instantiates the
    variable earlier than the explicit instantiation. chained*: reached through an evaluated function.
  da_defarg_N        clang 33->33    g++ 33->18   
  da_defarg_only_N   clang 16->16    g++ 32->16   
  da_nsdmi_N         clang 33->33    g++ 33->18   
  da_nsdmi_only_N    clang 16->16    g++ 32->16   
  da_body_N          clang 33->33    g++ 33->18   
  da_body_only_N     clang 32->32    g++ 32->16   
  da_sizeof_N        clang 33->33    g++ 18->18   
  da_defarg_V        clang 33->33    g++ 33->18   
  da_defarg_only_V   clang 16->16    g++ 32->16   
  da_nsdmi_V         clang 33->33    g++ 33->18   
  da_nsdmi_only_V    clang 16->16    g++ 32->16   
  da_body_V          clang 33->33    g++ 33->18   
  da_body_only_V     clang 32->32    g++ 32->16   
  da_sizeof_V        clang 33->33    g++ 18->18   
  dc_defarg          clang 33->18    g++ 18->18   
  dc_nsdmi           clang 33->18    g++ 18->18   
  dc_memdefarg       clang 33->18    g++ 18->18   
  dc_none            clang 33->18    g++ 33->18   
  oocdef             clang 45->45    g++ 45->30   
  nested_sa          clang 193->193  g++ 130->115 
  nested_body        clang 193->193  g++ 112->112 
  right_gap          clang 45->45    g++ 30->30   
  expl_move_cls      clang 45->45    g++ 45->30   
  expl_move_mem      clang 45->45    g++ 45->30   
  expl_cand_cls      clang 45->45    g++ 30->45   
  expl_cand_mem      clang 45->45    g++ 30->45   
  expl_extern        clang 45->45    g++ 27->27   
  nonconst_cross     clang 45->45    g++ 30->45   
  chained            clang 45->45    g++ 30->45   
  chained_nonconst   clang 45->45    g++ 30->45   

coord/ (second set; clang 19 = clang 22 first, then g++ 14, then kiln at main):
  da.cpp  default argument names vt<1>, f uses vt<2>, h uses vt<1>:
          clang vt1=2 vt2=1 (-DSWAP: vt1=1 vt2=2)   g++ and kiln vt1=1 vt2=2 in both
  dn.cpp  named only in a default argument and a default member initializer:
          clang a=1 c=2 n=2 (never initialized)     g++ a=1 c=4 n=4     kiln a=3 c=4 n=4
  ei.cpp  explicit instantiation between ordinary variables: clang and kiln a=2 m=1 c=3, g++ a=1 m=2 c=3;
          -DEARLY (an earlier implicit requirement): all a=2 m=1 c=3  (first requirement wins)
