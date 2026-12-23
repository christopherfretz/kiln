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

client3/<name>/{pre,post}/m.cpp with dep/d.h: third set (exit codes pre -> post below). iu_*: a variable
with a start-up moment is required only THROUGH the initializer of a variable first required in a default
argument / default member initializer (plain: that variable has dynamic initialization; const: it is
constant-initialized): the entry of the inner variable must carry IF_USED too (inherited at any depth
and through the queue). cc_*: the same exchange of two functions for a variable template, a member
variable template, a class template member and a constexpr one. Same acceptance as client2.
  iu_plain_V_defarg          clang 7->7     g++ 50->7   
  iu_plain_V_nsdmi           clang 7->7     g++ 50->7   
  iu_plain_N_defarg          clang 7->7     g++ 50->7   
  iu_plain_N_nsdmi           clang 7->7     g++ 50->7   
  iu_plain_O_defarg          clang 7->7     g++ 50->7   
  iu_plain_O_nsdmi           clang 7->7     g++ 50->7   
  iu_const_V_defarg          clang 7->7     g++ 50->7   
  iu_const_V_nsdmi           clang 7->7     g++ 50->7   
  iu_const_N_defarg          clang 7->7     g++ 50->7   
  iu_const_N_nsdmi           clang 7->7     g++ 50->7   
  iu_const_O_defarg          clang 7->7     g++ 50->7   
  iu_const_O_nsdmi           clang 7->7     g++ 50->7   
  iu_plain_V_memdefarg       clang 7->7     g++ 50->7   
  iu_plain_V_lam             clang 7->7     g++ 50->7   
  iu_plain_V_local           clang 7->7     g++ 50->7   
  iu_plain_V_nested          clang 7->7     g++ 50->7   
  iu_plain_V_arg             clang 7->7     g++ 50->7   
  iu_plain_V_defarg_call     clang 7->7     g++ 50->7   
  iu_plain_V_defarg_size     clang 7->7     g++ 50->7   
  iu_plain_V_defarg_member   clang 7->7     g++ 50->7   
  iu_plain_V_defarg_base     clang 7->7     g++ 50->7   
  iu_const_V_memdefarg       clang 7->7     g++ 50->7   
  iu_const_V_lam             clang 7->7     g++ 50->7   
  iu_const_V_local           clang 7->7     g++ 50->7   
  iu_const_V_nested          clang 7->7     g++ 50->7   
  iu_const_V_arg             clang 7->7     g++ 50->7   
  iu_const_V_defarg_call     clang 7->7     g++ 50->7   
  iu_const_V_defarg_size     clang 7->7     g++ 50->7   
  iu_const_V_defarg_member   clang 7->7     g++ 50->7   
  iu_const_V_defarg_base     clang 7->7     g++ 50->7   
  iu_late_const              clang 50->7    g++ 50->7   
  iu_late_plain              clang 7->7     g++ 50->7   
  iu_right_gap               clang 7->7     g++ 7->7    
  iu_right_hidden            clang 7->7     g++ 7->7    
  cc_vt_defarg               clang 18->33   g++ 18->18  
  cc_vt_nsdmi                clang 18->33   g++ 18->18  
  cc_vt_none                 clang 18->33   g++ 18->33  
  cc_vt_cross                clang 33->33   g++ 33->18  
  cc_wt_defarg               clang 18->33   g++ 18->18  
  cc_wt_nsdmi                clang 18->33   g++ 18->18  
  cc_wt_none                 clang 18->33   g++ 18->33  
  cc_wt_cross                clang 33->33   g++ 33->18  
  cc_ct_defarg               clang 18->33   g++ 18->18  
  cc_ct_nsdmi                clang 18->33   g++ 18->18  
  cc_ct_none                 clang 18->33   g++ 18->33  
  cc_ct_cross                clang 33->33   g++ 33->18  
  cc_zt_defarg               clang 18->33   g++ 18->18  
  cc_zt_nsdmi                clang 18->33   g++ 18->18  
  cc_zt_none                 clang 18->33   g++ 18->33  
  cc_zt_cross                clang 33->33   g++ 33->18  

coord/iu.cpp: N<1>::m required through vt<1> named in a default argument; h uses vt<1>, f uses N<2>::m:
          clang N1=1 N2=2 (-DSWAP: N1=2 N2=1)   g++ N1=1 N2=2 in both   kiln at main N1=2 N2=1 in both

client4/<name>/{pre,post}/m.cpp with dep/d.h (-I dep): needs that arise inside an instantiated function body.
g++ instantiates most function bodies at the end of the unit; exit code a*16+c*4+X<int>::m:
45 = before a, 30 = between a and c, 27 = after c. Exit codes pre->post (clang 19, g++ 14, kiln main 2f67609a4):
  extern_inl_cls_mv_def    clang 45->45  g++ 30->27  kiln 45->45
  extern_inl_cls_mv_need   clang 45->45  g++ 27->27  kiln 45->45
  extern_out_cls_d_end     clang 45->45  g++ 27->27  kiln 45->45
  extern_out_cls_d_first   clang 45->45  g++ 30->30  kiln 45->45
  extern_out_cls_d_mid     clang 45->45  g++ 27->27  kiln 45->45
  extern_out_cls_mv_def    clang 45->45  g++ 30->27  kiln 45->45
  extern_out_mem_mv_def    clang 45->45  g++ 30->27  kiln 45->45
  ifu_fn_root              clang 18->33  g++ 18->33  kiln 18->33
  ifu_fn_root_ctl          clang 18->33  g++ 18->33  kiln 18->33
  place_autofn             clang 45->45  g++ 45->45  kiln 45->45
  place_cfn                clang 45->45  g++ 27->27  kiln 45->45
  place_cfn_const          clang 45->45  g++ 45->45  kiln 45->45
  place_cfn_ptr            clang 45->45  g++ 27->27  kiln 45->45
  place_ctor               clang 45->45  g++ 27->27  kiln 45->45
  place_direct             clang 45->45  g++ 45->45  kiln 45->45
  place_fn                 clang 45->45  g++ 27->27  kiln 45->45
  place_fn_cfn             clang 45->45  g++ 27->27  kiln 45->45
  place_fn_var             clang 45->45  g++ 27->27  kiln 45->45
  place_lam                clang 45->45  g++ 45->45  kiln 45->45
  place_mem                clang 45->45  g++ 27->27  kiln 45->45
  place_nondep             clang 45->45  g++ 27->27  kiln 45->45
  place_nsdmi              clang 45->45  g++ 45->45  kiln 45->45
  place_var                clang 45->45  g++ 45->45  kiln 45->45
  place_var_cfn            clang 45->45  g++ 45->45  kiln 45->45
  place_var_fn             clang 45->45  g++ 27->27  kiln 45->45
  place_var_fnptr          clang 45->45  g++ 27->27  kiln 45->45
  place_var_lam            clang 45->45  g++ 45->45  kiln 45->45
  place_vdtor              clang 45->45  g++ 27->27  kiln 45->45
  place_vtbl               clang 45->45  g++ 27->27  kiln 45->45
  root_fn__cand            clang 45->45  g++ 27->30  kiln 45->45
  root_fn__move            clang 45->45  g++ 30->27  kiln 45->45
  root_mem__cand           clang 45->45  g++ 27->30  kiln 45->45
  root_mem__move           clang 45->45  g++ 30->27  kiln 45->45
  root_var__cand           clang 45->45  g++ 45->45  kiln 45->45
  root_var__move           clang 45->45  g++ 45->45  kiln 45->45
  root_varfn__cand         clang 45->45  g++ 27->30  kiln 45->45
  root_varfn__move         clang 45->45  g++ 30->27  kiln 45->45
  same_gap_cfn__X          clang 45->45  g++ 27->45  kiln 45->45
  same_gap_cfn__cf         clang 45->45  g++ 27->45  kiln 45->45
  same_gap_cfn_ptr__X      clang 45->45  g++ 27->45  kiln 45->45
  same_gap_ctor__vt        clang 45->45  g++ 27->45  kiln 45->45
  same_gap_fn__vt          clang 45->45  g++ 27->45  kiln 45->45
  same_gap_fn_cfn__vt      clang 45->45  g++ 27->45  kiln 45->45
  same_gap_fn_var__vt      clang 45->45  g++ 27->45  kiln 45->45
  same_gap_mem__vt         clang 45->45  g++ 27->45  kiln 45->45
  same_gap_nondep__vt      clang 45->45  g++ 27->45  kiln 45->45
  same_gap_var_fn__vt      clang 45->45  g++ 27->45  kiln 45->45
  same_gap_var_fnptr__vt   clang 45->45  g++ 27->45  kiln 45->45
  same_gap_vdtor__vt       clang 45->45  g++ 27->45  kiln 45->45
  same_gap_vtbl__vt        clang 45->45  g++ 27->45  kiln 45->45
