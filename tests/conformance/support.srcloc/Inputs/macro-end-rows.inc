// The rows of macro-end-table-run.cpp: <form>__<kind>, each of 17 kinds of
// source-location use in each form of macro invocation, then single forms.
// CE is `constexpr` or empty. macro-end-expected.inc has the positions: a
// line added or moved here changes them. line_mid2's trailing blank is meant.
#define ID(c) c
#define NEST(x) ID(x)
#define TW2(x) second(x, x)
#define TW1(x) first(x, x)
#define ALIAS ID
#define STR(x) (void(#x), x)
#define HEAD ID(
#define CAT(a, b) a##b
#define EMPTY
#define DEFER(x) x EMPTY
#define EVAL(...) __VA_ARGS__
#define VAO(x, ...) __VA_OPT__(junk) x
#define PRG(x) _Pragma("clang diagnostic push") x _Pragma("clang diagnostic pop")
#define VA(...) __VA_ARGS__
#define OBJ_D mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE())
#define FN_D() mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE())
#define BI_D ID(mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()))
#define BF_D() NEST(  mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()) )
#define OBJ_S from(std::source_location::current())
#define FN_S() from(std::source_location::current())
#define BI_S ID(from(std::source_location::current()))
#define BF_S() NEST(  from(std::source_location::current()) )
#define OBJ_A pos()
#define FN_A() pos()
#define BI_A ID(pos())
#define BF_A() NEST(  pos() )
#define OBJ_B sl()
#define FN_B() sl()
#define BI_B ID(sl())
#define BF_B() NEST(  sl() )
#define OBJ_V cv()
#define FN_V() cv()
#define BI_V ID(cv())
#define BF_V() NEST(  cv() )
#define OBJ_W cvs()
#define FN_W() cvs()
#define BI_W ID(cvs())
#define BF_W() NEST(  cvs() )
#define OBJ_G ag(Agg{})
#define FN_G() ag(Agg{})
#define BI_G ID(ag(Agg{}))
#define BF_G() NEST(  ag(Agg{}) )
#define OBJ_H ags(Agg{})
#define FN_H() ags(Agg{})
#define BI_H ID(ags(Agg{}))
#define BF_H() NEST(  ags(Agg{}) )
#define OBJ_J ag(Agg())
#define FN_J() ag(Agg())
#define BI_J ID(ag(Agg()))
#define BF_J() NEST(  ag(Agg()) )
#define OBJ_C Ctr().p()
#define FN_C() Ctr().p()
#define BI_C ID(Ctr().p())
#define BF_C() NEST(  Ctr().p() )
#define OBJ_Q CA().v
#define FN_Q() CA().v
#define BI_Q ID(CA().v)
#define BF_Q() NEST(  CA().v )
#define OBJ_I ci("x")
#define FN_I() ci("x")
#define BI_I ID(ci("x"))
#define BF_I() NEST(  ci("x") )
#define OBJ_O fo()
#define FN_O() fo()
#define BI_O ID(fo())
#define BF_O() NEST(  fo() )
#define OBJ_M fo.m()
#define FN_M() fo.m()
#define BI_M ID(fo.m())
#define BF_M() NEST(  fo.m() )
#define OBJ_U outer()
#define FN_U() outer()
#define BI_U ID(outer())
#define BF_U() NEST(  outer() )
#define OBJ_E mdef()
#define FN_E() mdef()
#define BI_E ID(mdef())
#define BF_E() NEST(  mdef() )
#define OBJ_F mdef2()
#define FN_F() mdef2()
#define BI_F ID(mdef2())
#define BF_F() NEST(  mdef2() )
P none__D() { CE P v = (mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE())); return v; }
P none__S() { CE P v = (from(std::source_location::current())); return v; }
P none__A() { CE P v = (pos()); return v; }
P none__B() { CE P v = (sl()); return v; }
P none__V() { CE P v = (cv()); return v; }
P none__W() { CE P v = (cvs()); return v; }
P none__G() { CE P v = (ag(Agg{})); return v; }
P none__H() { CE P v = (ags(Agg{})); return v; }
P none__J() { CE P v = (ag(Agg())); return v; }
P none__C() { CE P v = (Ctr().p()); return v; }
P none__Q() { CE P v = (CA().v); return v; }
P none__I() { CE P v = (ci("x")); return v; }
P none__O() { CE P v = (fo()); return v; }
P none__M() { CE P v = (fo.m()); return v; }
P none__U() { CE P v = (outer()); return v; }
P none__E() { CE P v = (mdef()); return v; }
P none__F() { CE P v = (mdef2()); return v; }
P id__D() { CE P v = (ID(mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()))); return v; }
P id__S() { CE P v = (ID(from(std::source_location::current()))); return v; }
P id__A() { CE P v = (ID(pos())); return v; }
P id__B() { CE P v = (ID(sl())); return v; }
P id__V() { CE P v = (ID(cv())); return v; }
P id__W() { CE P v = (ID(cvs())); return v; }
P id__G() { CE P v = (ID(ag(Agg{}))); return v; }
P id__H() { CE P v = (ID(ags(Agg{}))); return v; }
P id__J() { CE P v = (ID(ag(Agg()))); return v; }
P id__C() { CE P v = (ID(Ctr().p())); return v; }
P id__Q() { CE P v = (ID(CA().v)); return v; }
P id__I() { CE P v = (ID(ci("x"))); return v; }
P id__O() { CE P v = (ID(fo())); return v; }
P id__M() { CE P v = (ID(fo.m())); return v; }
P id__U() { CE P v = (ID(outer())); return v; }
P id__E() { CE P v = (ID(mdef())); return v; }
P id__F() { CE P v = (ID(mdef2())); return v; }
P id_sp__D() { CE P v = (ID(   mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE())   )); return v; }
P id_sp__S() { CE P v = (ID(   from(std::source_location::current())   )); return v; }
P id_sp__A() { CE P v = (ID(   pos()   )); return v; }
P id_sp__B() { CE P v = (ID(   sl()   )); return v; }
P id_sp__V() { CE P v = (ID(   cv()   )); return v; }
P id_sp__W() { CE P v = (ID(   cvs()   )); return v; }
P id_sp__G() { CE P v = (ID(   ag(Agg{})   )); return v; }
P id_sp__H() { CE P v = (ID(   ags(Agg{})   )); return v; }
P id_sp__J() { CE P v = (ID(   ag(Agg())   )); return v; }
P id_sp__C() { CE P v = (ID(   Ctr().p()   )); return v; }
P id_sp__Q() { CE P v = (ID(   CA().v   )); return v; }
P id_sp__I() { CE P v = (ID(   ci("x")   )); return v; }
P id_sp__O() { CE P v = (ID(   fo()   )); return v; }
P id_sp__M() { CE P v = (ID(   fo.m()   )); return v; }
P id_sp__U() { CE P v = (ID(   outer()   )); return v; }
P id_sp__E() { CE P v = (ID(   mdef()   )); return v; }
P id_sp__F() { CE P v = (ID(   mdef2()   )); return v; }
P id_nl__D() { CE P v = (ID(
     mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()))); return v; }
P id_nl__S() { CE P v = (ID(
     from(std::source_location::current()))); return v; }
P id_nl__A() { CE P v = (ID(
     pos())); return v; }
P id_nl__B() { CE P v = (ID(
     sl())); return v; }
P id_nl__V() { CE P v = (ID(
     cv())); return v; }
P id_nl__W() { CE P v = (ID(
     cvs())); return v; }
P id_nl__G() { CE P v = (ID(
     ag(Agg{}))); return v; }
P id_nl__H() { CE P v = (ID(
     ags(Agg{}))); return v; }
P id_nl__J() { CE P v = (ID(
     ag(Agg()))); return v; }
P id_nl__C() { CE P v = (ID(
     Ctr().p())); return v; }
P id_nl__Q() { CE P v = (ID(
     CA().v)); return v; }
P id_nl__I() { CE P v = (ID(
     ci("x"))); return v; }
P id_nl__O() { CE P v = (ID(
     fo())); return v; }
P id_nl__M() { CE P v = (ID(
     fo.m())); return v; }
P id_nl__U() { CE P v = (ID(
     outer())); return v; }
P id_nl__E() { CE P v = (ID(
     mdef())); return v; }
P id_nl__F() { CE P v = (ID(
     mdef2())); return v; }
P id_close_later__D() { CE P v = (ID(
   mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE())
  )); return v; }
P id_close_later__S() { CE P v = (ID(
   from(std::source_location::current())
  )); return v; }
P id_close_later__A() { CE P v = (ID(
   pos()
  )); return v; }
P id_close_later__B() { CE P v = (ID(
   sl()
  )); return v; }
P id_close_later__V() { CE P v = (ID(
   cv()
  )); return v; }
P id_close_later__W() { CE P v = (ID(
   cvs()
  )); return v; }
P id_close_later__G() { CE P v = (ID(
   ag(Agg{})
  )); return v; }
P id_close_later__H() { CE P v = (ID(
   ags(Agg{})
  )); return v; }
P id_close_later__J() { CE P v = (ID(
   ag(Agg())
  )); return v; }
P id_close_later__C() { CE P v = (ID(
   Ctr().p()
  )); return v; }
P id_close_later__Q() { CE P v = (ID(
   CA().v
  )); return v; }
P id_close_later__I() { CE P v = (ID(
   ci("x")
  )); return v; }
P id_close_later__O() { CE P v = (ID(
   fo()
  )); return v; }
P id_close_later__M() { CE P v = (ID(
   fo.m()
  )); return v; }
P id_close_later__U() { CE P v = (ID(
   outer()
  )); return v; }
P id_close_later__E() { CE P v = (ID(
   mdef()
  )); return v; }
P id_close_later__F() { CE P v = (ID(
   mdef2()
  )); return v; }
P nest__D() { CE P v = (NEST(   mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()))); return v; }
P nest__S() { CE P v = (NEST(   from(std::source_location::current()))); return v; }
P nest__A() { CE P v = (NEST(   pos())); return v; }
P nest__B() { CE P v = (NEST(   sl())); return v; }
P nest__V() { CE P v = (NEST(   cv())); return v; }
P nest__W() { CE P v = (NEST(   cvs())); return v; }
P nest__G() { CE P v = (NEST(   ag(Agg{}))); return v; }
P nest__H() { CE P v = (NEST(   ags(Agg{}))); return v; }
P nest__J() { CE P v = (NEST(   ag(Agg()))); return v; }
P nest__C() { CE P v = (NEST(   Ctr().p())); return v; }
P nest__Q() { CE P v = (NEST(   CA().v)); return v; }
P nest__I() { CE P v = (NEST(   ci("x"))); return v; }
P nest__O() { CE P v = (NEST(   fo())); return v; }
P nest__M() { CE P v = (NEST(   fo.m())); return v; }
P nest__U() { CE P v = (NEST(   outer())); return v; }
P nest__E() { CE P v = (NEST(   mdef())); return v; }
P nest__F() { CE P v = (NEST(   mdef2())); return v; }
P nest_nl__D() { CE P v = (NEST(
  ID(mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()))
 )); return v; }
P nest_nl__S() { CE P v = (NEST(
  ID(from(std::source_location::current()))
 )); return v; }
P nest_nl__A() { CE P v = (NEST(
  ID(pos())
 )); return v; }
P nest_nl__B() { CE P v = (NEST(
  ID(sl())
 )); return v; }
P nest_nl__V() { CE P v = (NEST(
  ID(cv())
 )); return v; }
P nest_nl__W() { CE P v = (NEST(
  ID(cvs())
 )); return v; }
P nest_nl__G() { CE P v = (NEST(
  ID(ag(Agg{}))
 )); return v; }
P nest_nl__H() { CE P v = (NEST(
  ID(ags(Agg{}))
 )); return v; }
P nest_nl__J() { CE P v = (NEST(
  ID(ag(Agg()))
 )); return v; }
P nest_nl__C() { CE P v = (NEST(
  ID(Ctr().p())
 )); return v; }
P nest_nl__Q() { CE P v = (NEST(
  ID(CA().v)
 )); return v; }
P nest_nl__I() { CE P v = (NEST(
  ID(ci("x"))
 )); return v; }
P nest_nl__O() { CE P v = (NEST(
  ID(fo())
 )); return v; }
P nest_nl__M() { CE P v = (NEST(
  ID(fo.m())
 )); return v; }
P nest_nl__U() { CE P v = (NEST(
  ID(outer())
 )); return v; }
P nest_nl__E() { CE P v = (NEST(
  ID(mdef())
 )); return v; }
P nest_nl__F() { CE P v = (NEST(
  ID(mdef2())
 )); return v; }
P nest_mid__D() { CE P v = (NEST(  ID( ID(mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE())) )   )); return v; }
P nest_mid__S() { CE P v = (NEST(  ID( ID(from(std::source_location::current())) )   )); return v; }
P nest_mid__A() { CE P v = (NEST(  ID( ID(pos()) )   )); return v; }
P nest_mid__B() { CE P v = (NEST(  ID( ID(sl()) )   )); return v; }
P nest_mid__V() { CE P v = (NEST(  ID( ID(cv()) )   )); return v; }
P nest_mid__W() { CE P v = (NEST(  ID( ID(cvs()) )   )); return v; }
P nest_mid__G() { CE P v = (NEST(  ID( ID(ag(Agg{})) )   )); return v; }
P nest_mid__H() { CE P v = (NEST(  ID( ID(ags(Agg{})) )   )); return v; }
P nest_mid__J() { CE P v = (NEST(  ID( ID(ag(Agg())) )   )); return v; }
P nest_mid__C() { CE P v = (NEST(  ID( ID(Ctr().p()) )   )); return v; }
P nest_mid__Q() { CE P v = (NEST(  ID( ID(CA().v) )   )); return v; }
P nest_mid__I() { CE P v = (NEST(  ID( ID(ci("x")) )   )); return v; }
P nest_mid__O() { CE P v = (NEST(  ID( ID(fo()) )   )); return v; }
P nest_mid__M() { CE P v = (NEST(  ID( ID(fo.m()) )   )); return v; }
P nest_mid__U() { CE P v = (NEST(  ID( ID(outer()) )   )); return v; }
P nest_mid__E() { CE P v = (NEST(  ID( ID(mdef()) )   )); return v; }
P nest_mid__F() { CE P v = (NEST(  ID( ID(mdef2()) )   )); return v; }
P obj__D() { CE P v = (      OBJ_D); return v; }
P obj__S() { CE P v = (      OBJ_S); return v; }
P obj__A() { CE P v = (      OBJ_A); return v; }
P obj__B() { CE P v = (      OBJ_B); return v; }
P obj__V() { CE P v = (      OBJ_V); return v; }
P obj__W() { CE P v = (      OBJ_W); return v; }
P obj__G() { CE P v = (      OBJ_G); return v; }
P obj__H() { CE P v = (      OBJ_H); return v; }
P obj__J() { CE P v = (      OBJ_J); return v; }
P obj__C() { CE P v = (      OBJ_C); return v; }
P obj__Q() { CE P v = (      OBJ_Q); return v; }
P obj__I() { CE P v = (      OBJ_I); return v; }
P obj__O() { CE P v = (      OBJ_O); return v; }
P obj__M() { CE P v = (      OBJ_M); return v; }
P obj__U() { CE P v = (      OBJ_U); return v; }
P obj__E() { CE P v = (      OBJ_E); return v; }
P obj__F() { CE P v = (      OBJ_F); return v; }
P fn__D() { CE P v = (   FN_D(  )); return v; }
P fn__S() { CE P v = (   FN_S(  )); return v; }
P fn__A() { CE P v = (   FN_A(  )); return v; }
P fn__B() { CE P v = (   FN_B(  )); return v; }
P fn__V() { CE P v = (   FN_V(  )); return v; }
P fn__W() { CE P v = (   FN_W(  )); return v; }
P fn__G() { CE P v = (   FN_G(  )); return v; }
P fn__H() { CE P v = (   FN_H(  )); return v; }
P fn__J() { CE P v = (   FN_J(  )); return v; }
P fn__C() { CE P v = (   FN_C(  )); return v; }
P fn__Q() { CE P v = (   FN_Q(  )); return v; }
P fn__I() { CE P v = (   FN_I(  )); return v; }
P fn__O() { CE P v = (   FN_O(  )); return v; }
P fn__M() { CE P v = (   FN_M(  )); return v; }
P fn__U() { CE P v = (   FN_U(  )); return v; }
P fn__E() { CE P v = (   FN_E(  )); return v; }
P fn__F() { CE P v = (   FN_F(  )); return v; }
P fn_nl__D() { CE P v = (FN_D(
   )); return v; }
P fn_nl__S() { CE P v = (FN_S(
   )); return v; }
P fn_nl__A() { CE P v = (FN_A(
   )); return v; }
P fn_nl__B() { CE P v = (FN_B(
   )); return v; }
P fn_nl__V() { CE P v = (FN_V(
   )); return v; }
P fn_nl__W() { CE P v = (FN_W(
   )); return v; }
P fn_nl__G() { CE P v = (FN_G(
   )); return v; }
P fn_nl__H() { CE P v = (FN_H(
   )); return v; }
P fn_nl__J() { CE P v = (FN_J(
   )); return v; }
P fn_nl__C() { CE P v = (FN_C(
   )); return v; }
P fn_nl__Q() { CE P v = (FN_Q(
   )); return v; }
P fn_nl__I() { CE P v = (FN_I(
   )); return v; }
P fn_nl__O() { CE P v = (FN_O(
   )); return v; }
P fn_nl__M() { CE P v = (FN_M(
   )); return v; }
P fn_nl__U() { CE P v = (FN_U(
   )); return v; }
P fn_nl__E() { CE P v = (FN_E(
   )); return v; }
P fn_nl__F() { CE P v = (FN_F(
   )); return v; }
P body_inv__D() { CE P v = (  BI_D); return v; }
P body_inv__S() { CE P v = (  BI_S); return v; }
P body_inv__A() { CE P v = (  BI_A); return v; }
P body_inv__B() { CE P v = (  BI_B); return v; }
P body_inv__V() { CE P v = (  BI_V); return v; }
P body_inv__W() { CE P v = (  BI_W); return v; }
P body_inv__G() { CE P v = (  BI_G); return v; }
P body_inv__H() { CE P v = (  BI_H); return v; }
P body_inv__J() { CE P v = (  BI_J); return v; }
P body_inv__C() { CE P v = (  BI_C); return v; }
P body_inv__Q() { CE P v = (  BI_Q); return v; }
P body_inv__I() { CE P v = (  BI_I); return v; }
P body_inv__O() { CE P v = (  BI_O); return v; }
P body_inv__M() { CE P v = (  BI_M); return v; }
P body_inv__U() { CE P v = (  BI_U); return v; }
P body_inv__E() { CE P v = (  BI_E); return v; }
P body_inv__F() { CE P v = (  BI_F); return v; }
P body_inv_fn__D() { CE P v = (BF_D(
  )); return v; }
P body_inv_fn__S() { CE P v = (BF_S(
  )); return v; }
P body_inv_fn__A() { CE P v = (BF_A(
  )); return v; }
P body_inv_fn__B() { CE P v = (BF_B(
  )); return v; }
P body_inv_fn__V() { CE P v = (BF_V(
  )); return v; }
P body_inv_fn__W() { CE P v = (BF_W(
  )); return v; }
P body_inv_fn__G() { CE P v = (BF_G(
  )); return v; }
P body_inv_fn__H() { CE P v = (BF_H(
  )); return v; }
P body_inv_fn__J() { CE P v = (BF_J(
  )); return v; }
P body_inv_fn__C() { CE P v = (BF_C(
  )); return v; }
P body_inv_fn__Q() { CE P v = (BF_Q(
  )); return v; }
P body_inv_fn__I() { CE P v = (BF_I(
  )); return v; }
P body_inv_fn__O() { CE P v = (BF_O(
  )); return v; }
P body_inv_fn__M() { CE P v = (BF_M(
  )); return v; }
P body_inv_fn__U() { CE P v = (BF_U(
  )); return v; }
P body_inv_fn__E() { CE P v = (BF_E(
  )); return v; }
P body_inv_fn__F() { CE P v = (BF_F(
  )); return v; }
P twice2__D() { CE P v = (TW2(  mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()))); return v; }
P twice2__S() { CE P v = (TW2(  from(std::source_location::current()))); return v; }
P twice2__A() { CE P v = (TW2(  pos())); return v; }
P twice2__B() { CE P v = (TW2(  sl())); return v; }
P twice2__V() { CE P v = (TW2(  cv())); return v; }
P twice2__W() { CE P v = (TW2(  cvs())); return v; }
P twice2__G() { CE P v = (TW2(  ag(Agg{}))); return v; }
P twice2__H() { CE P v = (TW2(  ags(Agg{}))); return v; }
P twice2__J() { CE P v = (TW2(  ag(Agg()))); return v; }
P twice2__C() { CE P v = (TW2(  Ctr().p())); return v; }
P twice2__Q() { CE P v = (TW2(  CA().v)); return v; }
P twice2__I() { CE P v = (TW2(  ci("x"))); return v; }
P twice2__O() { CE P v = (TW2(  fo())); return v; }
P twice2__M() { CE P v = (TW2(  fo.m())); return v; }
P twice2__U() { CE P v = (TW2(  outer())); return v; }
P twice2__E() { CE P v = (TW2(  mdef())); return v; }
P twice2__F() { CE P v = (TW2(  mdef2())); return v; }
P twice1__D() { CE P v = (TW1(
  mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()))); return v; }
P twice1__S() { CE P v = (TW1(
  from(std::source_location::current()))); return v; }
P twice1__A() { CE P v = (TW1(
  pos())); return v; }
P twice1__B() { CE P v = (TW1(
  sl())); return v; }
P twice1__V() { CE P v = (TW1(
  cv())); return v; }
P twice1__W() { CE P v = (TW1(
  cvs())); return v; }
P twice1__G() { CE P v = (TW1(
  ag(Agg{}))); return v; }
P twice1__H() { CE P v = (TW1(
  ags(Agg{}))); return v; }
P twice1__J() { CE P v = (TW1(
  ag(Agg()))); return v; }
P twice1__C() { CE P v = (TW1(
  Ctr().p())); return v; }
P twice1__Q() { CE P v = (TW1(
  CA().v)); return v; }
P twice1__I() { CE P v = (TW1(
  ci("x"))); return v; }
P twice1__O() { CE P v = (TW1(
  fo())); return v; }
P twice1__M() { CE P v = (TW1(
  fo.m())); return v; }
P twice1__U() { CE P v = (TW1(
  outer())); return v; }
P twice1__E() { CE P v = (TW1(
  mdef())); return v; }
P twice1__F() { CE P v = (TW1(
  mdef2())); return v; }
P alias__D() { CE P v = (ALIAS   (mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()) )); return v; }
P alias__S() { CE P v = (ALIAS   (from(std::source_location::current()) )); return v; }
P alias__A() { CE P v = (ALIAS   (pos() )); return v; }
P alias__B() { CE P v = (ALIAS   (sl() )); return v; }
P alias__V() { CE P v = (ALIAS   (cv() )); return v; }
P alias__W() { CE P v = (ALIAS   (cvs() )); return v; }
P alias__G() { CE P v = (ALIAS   (ag(Agg{}) )); return v; }
P alias__H() { CE P v = (ALIAS   (ags(Agg{}) )); return v; }
P alias__J() { CE P v = (ALIAS   (ag(Agg()) )); return v; }
P alias__C() { CE P v = (ALIAS   (Ctr().p() )); return v; }
P alias__Q() { CE P v = (ALIAS   (CA().v )); return v; }
P alias__I() { CE P v = (ALIAS   (ci("x") )); return v; }
P alias__O() { CE P v = (ALIAS   (fo() )); return v; }
P alias__M() { CE P v = (ALIAS   (fo.m() )); return v; }
P alias__U() { CE P v = (ALIAS   (outer() )); return v; }
P alias__E() { CE P v = (ALIAS   (mdef() )); return v; }
P alias__F() { CE P v = (ALIAS   (mdef2() )); return v; }
P alias_nl__D() { CE P v = (ALIAS
  (
mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE())
 )); return v; }
P alias_nl__S() { CE P v = (ALIAS
  (
from(std::source_location::current())
 )); return v; }
P alias_nl__A() { CE P v = (ALIAS
  (
pos()
 )); return v; }
P alias_nl__B() { CE P v = (ALIAS
  (
sl()
 )); return v; }
P alias_nl__V() { CE P v = (ALIAS
  (
cv()
 )); return v; }
P alias_nl__W() { CE P v = (ALIAS
  (
cvs()
 )); return v; }
P alias_nl__G() { CE P v = (ALIAS
  (
ag(Agg{})
 )); return v; }
P alias_nl__H() { CE P v = (ALIAS
  (
ags(Agg{})
 )); return v; }
P alias_nl__J() { CE P v = (ALIAS
  (
ag(Agg())
 )); return v; }
P alias_nl__C() { CE P v = (ALIAS
  (
Ctr().p()
 )); return v; }
P alias_nl__Q() { CE P v = (ALIAS
  (
CA().v
 )); return v; }
P alias_nl__I() { CE P v = (ALIAS
  (
ci("x")
 )); return v; }
P alias_nl__O() { CE P v = (ALIAS
  (
fo()
 )); return v; }
P alias_nl__M() { CE P v = (ALIAS
  (
fo.m()
 )); return v; }
P alias_nl__U() { CE P v = (ALIAS
  (
outer()
 )); return v; }
P alias_nl__E() { CE P v = (ALIAS
  (
mdef()
 )); return v; }
P alias_nl__F() { CE P v = (ALIAS
  (
mdef2()
 )); return v; }
P stringize__D() { CE P v = (STR(  mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()) )); return v; }
P stringize__S() { CE P v = (STR(  from(std::source_location::current()) )); return v; }
P stringize__A() { CE P v = (STR(  pos() )); return v; }
P stringize__B() { CE P v = (STR(  sl() )); return v; }
P stringize__V() { CE P v = (STR(  cv() )); return v; }
P stringize__W() { CE P v = (STR(  cvs() )); return v; }
P stringize__G() { CE P v = (STR(  ag(Agg{}) )); return v; }
P stringize__H() { CE P v = (STR(  ags(Agg{}) )); return v; }
P stringize__J() { CE P v = (STR(  ag(Agg()) )); return v; }
P stringize__C() { CE P v = (STR(  Ctr().p() )); return v; }
P stringize__Q() { CE P v = (STR(  CA().v )); return v; }
P stringize__I() { CE P v = (STR(  ci("x") )); return v; }
P stringize__O() { CE P v = (STR(  fo() )); return v; }
P stringize__M() { CE P v = (STR(  fo.m() )); return v; }
P stringize__U() { CE P v = (STR(  outer() )); return v; }
P stringize__E() { CE P v = (STR(  mdef() )); return v; }
P stringize__F() { CE P v = (STR(  mdef2() )); return v; }
P head__D() { CE P v = (HEAD mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()) )); return v; }
P head__S() { CE P v = (HEAD from(std::source_location::current()) )); return v; }
P head__A() { CE P v = (HEAD pos() )); return v; }
P head__B() { CE P v = (HEAD sl() )); return v; }
P head__V() { CE P v = (HEAD cv() )); return v; }
P head__W() { CE P v = (HEAD cvs() )); return v; }
P head__G() { CE P v = (HEAD ag(Agg{}) )); return v; }
P head__H() { CE P v = (HEAD ags(Agg{}) )); return v; }
P head__J() { CE P v = (HEAD ag(Agg()) )); return v; }
P head__C() { CE P v = (HEAD Ctr().p() )); return v; }
P head__Q() { CE P v = (HEAD CA().v )); return v; }
P head__I() { CE P v = (HEAD ci("x") )); return v; }
P head__O() { CE P v = (HEAD fo() )); return v; }
P head__M() { CE P v = (HEAD fo.m() )); return v; }
P head__U() { CE P v = (HEAD outer() )); return v; }
P head__E() { CE P v = (HEAD mdef() )); return v; }
P head__F() { CE P v = (HEAD mdef2() )); return v; }
P head_nl__D() { CE P v = (HEAD
 mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE())
    )); return v; }
P head_nl__S() { CE P v = (HEAD
 from(std::source_location::current())
    )); return v; }
P head_nl__A() { CE P v = (HEAD
 pos()
    )); return v; }
P head_nl__B() { CE P v = (HEAD
 sl()
    )); return v; }
P head_nl__V() { CE P v = (HEAD
 cv()
    )); return v; }
P head_nl__W() { CE P v = (HEAD
 cvs()
    )); return v; }
P head_nl__G() { CE P v = (HEAD
 ag(Agg{})
    )); return v; }
P head_nl__H() { CE P v = (HEAD
 ags(Agg{})
    )); return v; }
P head_nl__J() { CE P v = (HEAD
 ag(Agg())
    )); return v; }
P head_nl__C() { CE P v = (HEAD
 Ctr().p()
    )); return v; }
P head_nl__Q() { CE P v = (HEAD
 CA().v
    )); return v; }
P head_nl__I() { CE P v = (HEAD
 ci("x")
    )); return v; }
P head_nl__O() { CE P v = (HEAD
 fo()
    )); return v; }
P head_nl__M() { CE P v = (HEAD
 fo.m()
    )); return v; }
P head_nl__U() { CE P v = (HEAD
 outer()
    )); return v; }
P head_nl__E() { CE P v = (HEAD
 mdef()
    )); return v; }
P head_nl__F() { CE P v = (HEAD
 mdef2()
    )); return v; }
P paste_name__D() { CE P v = (CAT(I,D)( mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()) )); return v; }
P paste_name__S() { CE P v = (CAT(I,D)( from(std::source_location::current()) )); return v; }
P paste_name__A() { CE P v = (CAT(I,D)( pos() )); return v; }
P paste_name__B() { CE P v = (CAT(I,D)( sl() )); return v; }
P paste_name__V() { CE P v = (CAT(I,D)( cv() )); return v; }
P paste_name__W() { CE P v = (CAT(I,D)( cvs() )); return v; }
P paste_name__G() { CE P v = (CAT(I,D)( ag(Agg{}) )); return v; }
P paste_name__H() { CE P v = (CAT(I,D)( ags(Agg{}) )); return v; }
P paste_name__J() { CE P v = (CAT(I,D)( ag(Agg()) )); return v; }
P paste_name__C() { CE P v = (CAT(I,D)( Ctr().p() )); return v; }
P paste_name__Q() { CE P v = (CAT(I,D)( CA().v )); return v; }
P paste_name__I() { CE P v = (CAT(I,D)( ci("x") )); return v; }
P paste_name__O() { CE P v = (CAT(I,D)( fo() )); return v; }
P paste_name__M() { CE P v = (CAT(I,D)( fo.m() )); return v; }
P paste_name__U() { CE P v = (CAT(I,D)( outer() )); return v; }
P paste_name__E() { CE P v = (CAT(I,D)( mdef() )); return v; }
P paste_name__F() { CE P v = (CAT(I,D)( mdef2() )); return v; }
P defer__D() { CE P v = (EVAL(DEFER(ID)(mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()))  )); return v; }
P defer__S() { CE P v = (EVAL(DEFER(ID)(from(std::source_location::current()))  )); return v; }
P defer__A() { CE P v = (EVAL(DEFER(ID)(pos())  )); return v; }
P defer__B() { CE P v = (EVAL(DEFER(ID)(sl())  )); return v; }
P defer__V() { CE P v = (EVAL(DEFER(ID)(cv())  )); return v; }
P defer__W() { CE P v = (EVAL(DEFER(ID)(cvs())  )); return v; }
P defer__G() { CE P v = (EVAL(DEFER(ID)(ag(Agg{}))  )); return v; }
P defer__H() { CE P v = (EVAL(DEFER(ID)(ags(Agg{}))  )); return v; }
P defer__J() { CE P v = (EVAL(DEFER(ID)(ag(Agg()))  )); return v; }
P defer__C() { CE P v = (EVAL(DEFER(ID)(Ctr().p())  )); return v; }
P defer__Q() { CE P v = (EVAL(DEFER(ID)(CA().v)  )); return v; }
P defer__I() { CE P v = (EVAL(DEFER(ID)(ci("x"))  )); return v; }
P defer__O() { CE P v = (EVAL(DEFER(ID)(fo())  )); return v; }
P defer__M() { CE P v = (EVAL(DEFER(ID)(fo.m())  )); return v; }
P defer__U() { CE P v = (EVAL(DEFER(ID)(outer())  )); return v; }
P defer__E() { CE P v = (EVAL(DEFER(ID)(mdef())  )); return v; }
P defer__F() { CE P v = (EVAL(DEFER(ID)(mdef2())  )); return v; }
P vaopt__D() { CE P v = (VAO(mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()) )); return v; }
P vaopt__S() { CE P v = (VAO(from(std::source_location::current()) )); return v; }
P vaopt__A() { CE P v = (VAO(pos() )); return v; }
P vaopt__B() { CE P v = (VAO(sl() )); return v; }
P vaopt__V() { CE P v = (VAO(cv() )); return v; }
P vaopt__W() { CE P v = (VAO(cvs() )); return v; }
P vaopt__G() { CE P v = (VAO(ag(Agg{}) )); return v; }
P vaopt__H() { CE P v = (VAO(ags(Agg{}) )); return v; }
P vaopt__J() { CE P v = (VAO(ag(Agg()) )); return v; }
P vaopt__C() { CE P v = (VAO(Ctr().p() )); return v; }
P vaopt__Q() { CE P v = (VAO(CA().v )); return v; }
P vaopt__I() { CE P v = (VAO(ci("x") )); return v; }
P vaopt__O() { CE P v = (VAO(fo() )); return v; }
P vaopt__M() { CE P v = (VAO(fo.m() )); return v; }
P vaopt__U() { CE P v = (VAO(outer() )); return v; }
P vaopt__E() { CE P v = (VAO(mdef() )); return v; }
P vaopt__F() { CE P v = (VAO(mdef2() )); return v; }
P pragma__D() { CE P v = (PRG( mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()) )); return v; }
P pragma__S() { CE P v = (PRG( from(std::source_location::current()) )); return v; }
P pragma__A() { CE P v = (PRG( pos() )); return v; }
P pragma__B() { CE P v = (PRG( sl() )); return v; }
P pragma__V() { CE P v = (PRG( cv() )); return v; }
P pragma__W() { CE P v = (PRG( cvs() )); return v; }
P pragma__G() { CE P v = (PRG( ag(Agg{}) )); return v; }
P pragma__H() { CE P v = (PRG( ags(Agg{}) )); return v; }
P pragma__J() { CE P v = (PRG( ag(Agg()) )); return v; }
P pragma__C() { CE P v = (PRG( Ctr().p() )); return v; }
P pragma__Q() { CE P v = (PRG( CA().v )); return v; }
P pragma__I() { CE P v = (PRG( ci("x") )); return v; }
P pragma__O() { CE P v = (PRG( fo() )); return v; }
P pragma__M() { CE P v = (PRG( fo.m() )); return v; }
P pragma__U() { CE P v = (PRG( outer() )); return v; }
P pragma__E() { CE P v = (PRG( mdef() )); return v; }
P pragma__F() { CE P v = (PRG( mdef2() )); return v; }
P comment__D() { CE P v = (ID(mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()) /* c */ // d
 /* e */ )); return v; }
P comment__S() { CE P v = (ID(from(std::source_location::current()) /* c */ // d
 /* e */ )); return v; }
P comment__A() { CE P v = (ID(pos() /* c */ // d
 /* e */ )); return v; }
P comment__B() { CE P v = (ID(sl() /* c */ // d
 /* e */ )); return v; }
P comment__V() { CE P v = (ID(cv() /* c */ // d
 /* e */ )); return v; }
P comment__W() { CE P v = (ID(cvs() /* c */ // d
 /* e */ )); return v; }
P comment__G() { CE P v = (ID(ag(Agg{}) /* c */ // d
 /* e */ )); return v; }
P comment__H() { CE P v = (ID(ags(Agg{}) /* c */ // d
 /* e */ )); return v; }
P comment__J() { CE P v = (ID(ag(Agg()) /* c */ // d
 /* e */ )); return v; }
P comment__C() { CE P v = (ID(Ctr().p() /* c */ // d
 /* e */ )); return v; }
P comment__Q() { CE P v = (ID(CA().v /* c */ // d
 /* e */ )); return v; }
P comment__I() { CE P v = (ID(ci("x") /* c */ // d
 /* e */ )); return v; }
P comment__O() { CE P v = (ID(fo() /* c */ // d
 /* e */ )); return v; }
P comment__M() { CE P v = (ID(fo.m() /* c */ // d
 /* e */ )); return v; }
P comment__U() { CE P v = (ID(outer() /* c */ // d
 /* e */ )); return v; }
P comment__E() { CE P v = (ID(mdef() /* c */ // d
 /* e */ )); return v; }
P comment__F() { CE P v = (ID(mdef2() /* c */ // d
 /* e */ )); return v; }
P splice__D() { CE P v = (ID(mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()) \
    )); return v; }
P splice__S() { CE P v = (ID(from(std::source_location::current()) \
    )); return v; }
P splice__A() { CE P v = (ID(pos() \
    )); return v; }
P splice__B() { CE P v = (ID(sl() \
    )); return v; }
P splice__V() { CE P v = (ID(cv() \
    )); return v; }
P splice__W() { CE P v = (ID(cvs() \
    )); return v; }
P splice__G() { CE P v = (ID(ag(Agg{}) \
    )); return v; }
P splice__H() { CE P v = (ID(ags(Agg{}) \
    )); return v; }
P splice__J() { CE P v = (ID(ag(Agg()) \
    )); return v; }
P splice__C() { CE P v = (ID(Ctr().p() \
    )); return v; }
P splice__Q() { CE P v = (ID(CA().v \
    )); return v; }
P splice__I() { CE P v = (ID(ci("x") \
    )); return v; }
P splice__O() { CE P v = (ID(fo() \
    )); return v; }
P splice__M() { CE P v = (ID(fo.m() \
    )); return v; }
P splice__U() { CE P v = (ID(outer() \
    )); return v; }
P splice__E() { CE P v = (ID(mdef() \
    )); return v; }
P splice__F() { CE P v = (ID(mdef2() \
    )); return v; }
P splice_name__D() { CE P v = (I\
D(mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()))); return v; }
P splice_name__S() { CE P v = (I\
D(from(std::source_location::current()))); return v; }
P splice_name__A() { CE P v = (I\
D(pos())); return v; }
P splice_name__B() { CE P v = (I\
D(sl())); return v; }
P splice_name__V() { CE P v = (I\
D(cv())); return v; }
P splice_name__W() { CE P v = (I\
D(cvs())); return v; }
P splice_name__G() { CE P v = (I\
D(ag(Agg{}))); return v; }
P splice_name__H() { CE P v = (I\
D(ags(Agg{}))); return v; }
P splice_name__J() { CE P v = (I\
D(ag(Agg()))); return v; }
P splice_name__C() { CE P v = (I\
D(Ctr().p())); return v; }
P splice_name__Q() { CE P v = (I\
D(CA().v)); return v; }
P splice_name__I() { CE P v = (I\
D(ci("x"))); return v; }
P splice_name__O() { CE P v = (I\
D(fo())); return v; }
P splice_name__M() { CE P v = (I\
D(fo.m())); return v; }
P splice_name__U() { CE P v = (I\
D(outer())); return v; }
P splice_name__E() { CE P v = (I\
D(mdef())); return v; }
P splice_name__F() { CE P v = (I\
D(mdef2())); return v; }
P tab__D() { CE P v = (ID(	mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE())	)); return v; }
P tab__S() { CE P v = (ID(	from(std::source_location::current())	)); return v; }
P tab__A() { CE P v = (ID(	pos()	)); return v; }
P tab__B() { CE P v = (ID(	sl()	)); return v; }
P tab__V() { CE P v = (ID(	cv()	)); return v; }
P tab__W() { CE P v = (ID(	cvs()	)); return v; }
P tab__G() { CE P v = (ID(	ag(Agg{})	)); return v; }
P tab__H() { CE P v = (ID(	ags(Agg{})	)); return v; }
P tab__J() { CE P v = (ID(	ag(Agg())	)); return v; }
P tab__C() { CE P v = (ID(	Ctr().p()	)); return v; }
P tab__Q() { CE P v = (ID(	CA().v	)); return v; }
P tab__I() { CE P v = (ID(	ci("x")	)); return v; }
P tab__O() { CE P v = (ID(	fo()	)); return v; }
P tab__M() { CE P v = (ID(	fo.m()	)); return v; }
P tab__U() { CE P v = (ID(	outer()	)); return v; }
P tab__E() { CE P v = (ID(	mdef()	)); return v; }
P tab__F() { CE P v = (ID(	mdef2()	)); return v; }
P outside_after__D() { CE P v = ((ID(0), mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()))); return v; }
P outside_after__S() { CE P v = ((ID(0), from(std::source_location::current()))); return v; }
P outside_after__A() { CE P v = ((ID(0), pos())); return v; }
P outside_after__B() { CE P v = ((ID(0), sl())); return v; }
P outside_after__V() { CE P v = ((ID(0), cv())); return v; }
P outside_after__W() { CE P v = ((ID(0), cvs())); return v; }
P outside_after__G() { CE P v = ((ID(0), ag(Agg{}))); return v; }
P outside_after__H() { CE P v = ((ID(0), ags(Agg{}))); return v; }
P outside_after__J() { CE P v = ((ID(0), ag(Agg()))); return v; }
P outside_after__C() { CE P v = ((ID(0), Ctr().p())); return v; }
P outside_after__Q() { CE P v = ((ID(0), CA().v)); return v; }
P outside_after__I() { CE P v = ((ID(0), ci("x"))); return v; }
P outside_after__O() { CE P v = ((ID(0), fo())); return v; }
P outside_after__M() { CE P v = ((ID(0), fo.m())); return v; }
P outside_after__U() { CE P v = ((ID(0), outer())); return v; }
P outside_after__E() { CE P v = ((ID(0), mdef())); return v; }
P outside_after__F() { CE P v = ((ID(0), mdef2())); return v; }
P part__D() { CE P v = (ID(ID(0)), ID(
1), mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE())); return v; }
P part__S() { CE P v = (ID(ID(0)), ID(
1), from(std::source_location::current())); return v; }
P part__A() { CE P v = (ID(ID(0)), ID(
1), pos()); return v; }
P part__B() { CE P v = (ID(ID(0)), ID(
1), sl()); return v; }
P part__V() { CE P v = (ID(ID(0)), ID(
1), cv()); return v; }
P part__W() { CE P v = (ID(ID(0)), ID(
1), cvs()); return v; }
P part__G() { CE P v = (ID(ID(0)), ID(
1), ag(Agg{})); return v; }
P part__H() { CE P v = (ID(ID(0)), ID(
1), ags(Agg{})); return v; }
P part__J() { CE P v = (ID(ID(0)), ID(
1), ag(Agg())); return v; }
P part__C() { CE P v = (ID(ID(0)), ID(
1), Ctr().p()); return v; }
P part__Q() { CE P v = (ID(ID(0)), ID(
1), CA().v); return v; }
P part__I() { CE P v = (ID(ID(0)), ID(
1), ci("x")); return v; }
P part__O() { CE P v = (ID(ID(0)), ID(
1), fo()); return v; }
P part__M() { CE P v = (ID(ID(0)), ID(
1), fo.m()); return v; }
P part__U() { CE P v = (ID(ID(0)), ID(
1), outer()); return v; }
P part__E() { CE P v = (ID(ID(0)), ID(
1), mdef()); return v; }
P part__F() { CE P v = (ID(ID(0)), ID(
1), mdef2()); return v; }
P cmd__D() { CE P v = (CMDID(  mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()) )); return v; }
P cmd__S() { CE P v = (CMDID(  from(std::source_location::current()) )); return v; }
P cmd__A() { CE P v = (CMDID(  pos() )); return v; }
P cmd__B() { CE P v = (CMDID(  sl() )); return v; }
P cmd__V() { CE P v = (CMDID(  cv() )); return v; }
P cmd__W() { CE P v = (CMDID(  cvs() )); return v; }
P cmd__G() { CE P v = (CMDID(  ag(Agg{}) )); return v; }
P cmd__H() { CE P v = (CMDID(  ags(Agg{}) )); return v; }
P cmd__J() { CE P v = (CMDID(  ag(Agg()) )); return v; }
P cmd__C() { CE P v = (CMDID(  Ctr().p() )); return v; }
P cmd__Q() { CE P v = (CMDID(  CA().v )); return v; }
P cmd__I() { CE P v = (CMDID(  ci("x") )); return v; }
P cmd__O() { CE P v = (CMDID(  fo() )); return v; }
P cmd__M() { CE P v = (CMDID(  fo.m() )); return v; }
P cmd__U() { CE P v = (CMDID(  outer() )); return v; }
P cmd__E() { CE P v = (CMDID(  mdef() )); return v; }
P cmd__F() { CE P v = (CMDID(  mdef2() )); return v; }
P hdrmacro__D() { CE P v = (HID(
mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()) )); return v; }
P hdrmacro__S() { CE P v = (HID(
from(std::source_location::current()) )); return v; }
P hdrmacro__A() { CE P v = (HID(
pos() )); return v; }
P hdrmacro__B() { CE P v = (HID(
sl() )); return v; }
P hdrmacro__V() { CE P v = (HID(
cv() )); return v; }
P hdrmacro__W() { CE P v = (HID(
cvs() )); return v; }
P hdrmacro__G() { CE P v = (HID(
ag(Agg{}) )); return v; }
P hdrmacro__H() { CE P v = (HID(
ags(Agg{}) )); return v; }
P hdrmacro__J() { CE P v = (HID(
ag(Agg()) )); return v; }
P hdrmacro__C() { CE P v = (HID(
Ctr().p() )); return v; }
P hdrmacro__Q() { CE P v = (HID(
CA().v )); return v; }
P hdrmacro__I() { CE P v = (HID(
ci("x") )); return v; }
P hdrmacro__O() { CE P v = (HID(
fo() )); return v; }
P hdrmacro__M() { CE P v = (HID(
fo.m() )); return v; }
P hdrmacro__U() { CE P v = (HID(
outer() )); return v; }
P hdrmacro__E() { CE P v = (HID(
mdef() )); return v; }
P hdrmacro__F() { CE P v = (HID(
mdef2() )); return v; }
P in_lambda__D() { CE P v = (VA([] { return mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()); }() )); return v; }
P in_lambda__S() { CE P v = (VA([] { return from(std::source_location::current()); }() )); return v; }
P in_lambda__A() { CE P v = (VA([] { return pos(); }() )); return v; }
P in_lambda__B() { CE P v = (VA([] { return sl(); }() )); return v; }
P in_lambda__V() { CE P v = (VA([] { return cv(); }() )); return v; }
P in_lambda__W() { CE P v = (VA([] { return cvs(); }() )); return v; }
P in_lambda__G() { CE P v = (VA([] { return ag(Agg{}); }() )); return v; }
P in_lambda__H() { CE P v = (VA([] { return ags(Agg{}); }() )); return v; }
P in_lambda__J() { CE P v = (VA([] { return ag(Agg()); }() )); return v; }
P in_lambda__C() { CE P v = (VA([] { return Ctr().p(); }() )); return v; }
P in_lambda__Q() { CE P v = (VA([] { return CA().v; }() )); return v; }
P in_lambda__I() { CE P v = (VA([] { return ci("x"); }() )); return v; }
P in_lambda__O() { CE P v = (VA([] { return fo(); }() )); return v; }
P in_lambda__M() { CE P v = (VA([] { return fo.m(); }() )); return v; }
P in_lambda__U() { CE P v = (VA([] { return outer(); }() )); return v; }
P in_lambda__E() { CE P v = (VA([] { return mdef(); }() )); return v; }
P in_lambda__F() { CE P v = (VA([] { return mdef2(); }() )); return v; }
#define CALLO(f) f(
#define PASTEB(a, b, c) mk(__builtin_##a(), __builtin_##b(), __builtin_##c())
#define SZ(x) #x
#define LOGS(x) ci(#x)
#define M2(a, b, c) (a, b)
#define BR {}
#define AGG_OPEN Agg{
P call_open() { CE P v = (CALLO(pos) )); return v; }
P call_open_nl() { CE P v = (CALLO(pos)
   )); return v; }
P callee_out() { CE P v = (pos ID(  ())); return v; }
P callee_mac() { CE P v = (ID(pos) ()); return v; }
P paste_callee() { CE P v = (CAT(po, s)()); return v; }
P paste_call() { CE P v = (CAT(po, s() )); return v; }
P paste_builtin() { CE P v = (mk(CAT(__builtin_, LINE)(), CAT(__builtin_, COLUMN)(), CAT(__builtin_, FILE )())); return v; }
P paste_in_mac() { CE P v = (PASTEB(  LINE, COLUMN  , FILE )); return v; }
P conv_arg_mac() { CE P v = (ci(ID("x"))); return v; }
P conv_strz() { CE P v = (ci(SZ( a b ))); return v; }
P conv_strz_nl() { CE P v = (ci(SZ(
 a b
  ))); return v; }
P strz_call() { CE P v = (LOGS(
 a + b
 )); return v; }
P ctor_arg() { CE P v = (CI("x").v); return v; }
P ctor_id() { CE P v = (CI(ID( "x" )).v); return v; }
P member_obj_mac() { CE P v = (ID(fo).m()); return v; }
P member_name_mac() { CE P v = (fo.ID(m)()); return v; }
P tpos_id() { CE P v = (ID( tpos(1) )); return v; }
P tpos_arg_mac() { CE P v = (tpos(ID( 1))); return v; }
P lam_def() { CE P v = (VA([](unsigned l = __builtin_LINE(), unsigned c = __builtin_COLUMN(), const char *f = __builtin_FILE()) { return mk(l, c, f); }(
 ) )); return v; }
P lam_def_nomac() { CE P v = ([](unsigned l = __builtin_LINE(), unsigned c = __builtin_COLUMN(), const char *f = __builtin_FILE()) { return mk(l, c, f); }()); return v; }
P lam_def_out() { CE P v = ([](unsigned l = VA(__builtin_LINE()  ), unsigned c = ID( __builtin_COLUMN()  ), const char *f = __builtin_FILE()) { return mk(l, c, f); }()); return v; }
P hinl() { CE P v = (hdr_inline()); return v; }
P hinl2() { CE P v = (hdr_inline2()); return v; }
P hinl_id() { CE P v = (ID( hdr_inline() )); return v; }
P args_multi() { CE P v = (M2( 0 ,
 pos()  ,
 0 )); return v; }
P ctor_brace() { CE P v = (CI{ID("x"  )}.v); return v; }
P agg_brace_mac() { CE P v = (ag(Agg ID( {} ))); return v; }
P agg_open_mac() { CE P v = (ag(Agg BR )); return v; }
P agg_open_mac2() { CE P v = (ag(AGG_OPEN }  )); return v; }
P paren_agg() { CE P v = (ag(ID(Agg())  )); return v; }
template <class T> constexpr P tf1() { return ID(
   pos()); }
template <class T> constexpr P tf2() { return ID( tpos(T()) ); }
template <class T> constexpr P tf3() { return ID(  mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()) ); }
template <class T> constexpr P tf4() { return ID(
  from(std::source_location::current()) ); }
template <class T> constexpr P tf5() { return ID( ag(Agg{}) ); }
template <class T> struct TA { unsigned l = __builtin_LINE(), c = __builtin_COLUMN(); T t{}; };
template <class T> constexpr P tf6() { TA<T> a = ID(
 TA<T>{} ); return {a.l, a.c, __FILE__}; }
template <class T> constexpr P tf7() { return ID( T{}.p() ); }
template <class T> constexpr P esc(T) { return ID( cv() ); }
#define DEFT(n) template <class T> constexpr P n() { return pos(); }
DEFT( tf8 )
#define CT(N) struct N { unsigned l = __builtin_LINE(), c = __builtin_COLUMN(); constexpr N() {} constexpr P p() const { return {l, c, __FILE__}; } }
CT( MacCtor );
struct InCls { unsigned l = ID( __builtin_LINE() ), c = ID( __builtin_COLUMN() ); P p = ID( pos()  ); constexpr InCls() {} };
struct InAg { unsigned l = ID( __builtin_LINE() ), c = ID( __builtin_COLUMN() ); P p = ID( pos()  ); };
P t1() { CE P v = (tf1<int>()); return v; }
P t2() { CE P v = (tf2<int>()); return v; }
P t3() { CE P v = (tf3<int>()); return v; }
P t4() { CE P v = (tf4<int>()); return v; }
P t5() { CE P v = (tf5<int>()); return v; }
P t6() { CE P v = (tf6<int>()); return v; }
P t7() { CE P v = (tf7<Ctr>()); return v; }
P t8() { CE P v = (ID( tf8<int>())); return v; }
P t_esc() { CE P v = (ID( esc(1) )); return v; }
P macctor() { CE P v = (MacCtor().p()); return v; }
P incls() { CE P v = (InCls().p); return v; }
P inclsl() { CE P v = (mk(InCls().l, InCls().c, "")); return v; }
P inagl() { CE P v = (mk(InAg{}.l, InAg{}.c, "")); return v; }
P inag() { CE P v = (InAg{}.p); return v; }
P inag_id() { CE P v = (ID( InAg{}.p )); return v; }
#line 5000 "foo.h"
P line_dir() { CE P v = (ID(
 pos() )); return v; }
P line_dirD() { CE P v = (ID(
 mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE())
 )); return v; }
# 6000 "mark.h" 1
P marker() { CE P v = (ID(
 sl() )); return v; }
P markerD() { CE P v = (ID(
 mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE()) )); return v; }
P line_mid() { CE P v = (ID( pos()
#line 7000 "mid.h"
  )); return v; }
P line_mid2() { CE P v = (ID( 
#line 7100 "mid2.h"
  pos())); return v; }
P line_midS() { CE P v = (ID( sl()
#line 7200 "mid3.h"
  )); return v; }
void run() {
  check("none__D", none__D());
  check("none__S", none__S());
  check("none__A", none__A());
  check("none__B", none__B());
  check("none__V", none__V());
  check("none__W", none__W());
  check("none__G", none__G());
  check("none__H", none__H());
  check("none__J", none__J());
  check("none__C", none__C());
  check("none__Q", none__Q());
  check("none__I", none__I());
  check("none__O", none__O());
  check("none__M", none__M());
  check("none__U", none__U());
  check("none__E", none__E());
  check("none__F", none__F());
  check("id__D", id__D());
  check("id__S", id__S());
  check("id__A", id__A());
  check("id__B", id__B());
  check("id__V", id__V());
  check("id__W", id__W());
  check("id__G", id__G());
  check("id__H", id__H());
  check("id__J", id__J());
  check("id__C", id__C());
  check("id__Q", id__Q());
  check("id__I", id__I());
  check("id__O", id__O());
  check("id__M", id__M());
  check("id__U", id__U());
  check("id__E", id__E());
  check("id__F", id__F());
  check("id_sp__D", id_sp__D());
  check("id_sp__S", id_sp__S());
  check("id_sp__A", id_sp__A());
  check("id_sp__B", id_sp__B());
  check("id_sp__V", id_sp__V());
  check("id_sp__W", id_sp__W());
  check("id_sp__G", id_sp__G());
  check("id_sp__H", id_sp__H());
  check("id_sp__J", id_sp__J());
  check("id_sp__C", id_sp__C());
  check("id_sp__Q", id_sp__Q());
  check("id_sp__I", id_sp__I());
  check("id_sp__O", id_sp__O());
  check("id_sp__M", id_sp__M());
  check("id_sp__U", id_sp__U());
  check("id_sp__E", id_sp__E());
  check("id_sp__F", id_sp__F());
  check("id_nl__D", id_nl__D());
  check("id_nl__S", id_nl__S());
  check("id_nl__A", id_nl__A());
  check("id_nl__B", id_nl__B());
  check("id_nl__V", id_nl__V());
  check("id_nl__W", id_nl__W());
  check("id_nl__G", id_nl__G());
  check("id_nl__H", id_nl__H());
  check("id_nl__J", id_nl__J());
  check("id_nl__C", id_nl__C());
  check("id_nl__Q", id_nl__Q());
  check("id_nl__I", id_nl__I());
  check("id_nl__O", id_nl__O());
  check("id_nl__M", id_nl__M());
  check("id_nl__U", id_nl__U());
  check("id_nl__E", id_nl__E());
  check("id_nl__F", id_nl__F());
  check("id_close_later__D", id_close_later__D());
  check("id_close_later__S", id_close_later__S());
  check("id_close_later__A", id_close_later__A());
  check("id_close_later__B", id_close_later__B());
  check("id_close_later__V", id_close_later__V());
  check("id_close_later__W", id_close_later__W());
  check("id_close_later__G", id_close_later__G());
  check("id_close_later__H", id_close_later__H());
  check("id_close_later__J", id_close_later__J());
  check("id_close_later__C", id_close_later__C());
  check("id_close_later__Q", id_close_later__Q());
  check("id_close_later__I", id_close_later__I());
  check("id_close_later__O", id_close_later__O());
  check("id_close_later__M", id_close_later__M());
  check("id_close_later__U", id_close_later__U());
  check("id_close_later__E", id_close_later__E());
  check("id_close_later__F", id_close_later__F());
  check("nest__D", nest__D());
  check("nest__S", nest__S());
  check("nest__A", nest__A());
  check("nest__B", nest__B());
  check("nest__V", nest__V());
  check("nest__W", nest__W());
  check("nest__G", nest__G());
  check("nest__H", nest__H());
  check("nest__J", nest__J());
  check("nest__C", nest__C());
  check("nest__Q", nest__Q());
  check("nest__I", nest__I());
  check("nest__O", nest__O());
  check("nest__M", nest__M());
  check("nest__U", nest__U());
  check("nest__E", nest__E());
  check("nest__F", nest__F());
  check("nest_nl__D", nest_nl__D());
  check("nest_nl__S", nest_nl__S());
  check("nest_nl__A", nest_nl__A());
  check("nest_nl__B", nest_nl__B());
  check("nest_nl__V", nest_nl__V());
  check("nest_nl__W", nest_nl__W());
  check("nest_nl__G", nest_nl__G());
  check("nest_nl__H", nest_nl__H());
  check("nest_nl__J", nest_nl__J());
  check("nest_nl__C", nest_nl__C());
  check("nest_nl__Q", nest_nl__Q());
  check("nest_nl__I", nest_nl__I());
  check("nest_nl__O", nest_nl__O());
  check("nest_nl__M", nest_nl__M());
  check("nest_nl__U", nest_nl__U());
  check("nest_nl__E", nest_nl__E());
  check("nest_nl__F", nest_nl__F());
  check("nest_mid__D", nest_mid__D());
  check("nest_mid__S", nest_mid__S());
  check("nest_mid__A", nest_mid__A());
  check("nest_mid__B", nest_mid__B());
  check("nest_mid__V", nest_mid__V());
  check("nest_mid__W", nest_mid__W());
  check("nest_mid__G", nest_mid__G());
  check("nest_mid__H", nest_mid__H());
  check("nest_mid__J", nest_mid__J());
  check("nest_mid__C", nest_mid__C());
  check("nest_mid__Q", nest_mid__Q());
  check("nest_mid__I", nest_mid__I());
  check("nest_mid__O", nest_mid__O());
  check("nest_mid__M", nest_mid__M());
  check("nest_mid__U", nest_mid__U());
  check("nest_mid__E", nest_mid__E());
  check("nest_mid__F", nest_mid__F());
  check("obj__D", obj__D());
  check("obj__S", obj__S());
  check("obj__A", obj__A());
  check("obj__B", obj__B());
  check("obj__V", obj__V());
  check("obj__W", obj__W());
  check("obj__G", obj__G());
  check("obj__H", obj__H());
  check("obj__J", obj__J());
  check("obj__C", obj__C());
  check("obj__Q", obj__Q());
  check("obj__I", obj__I());
  check("obj__O", obj__O());
  check("obj__M", obj__M());
  check("obj__U", obj__U());
  check("obj__E", obj__E());
  check("obj__F", obj__F());
  check("fn__D", fn__D());
  check("fn__S", fn__S());
  check("fn__A", fn__A());
  check("fn__B", fn__B());
  check("fn__V", fn__V());
  check("fn__W", fn__W());
  check("fn__G", fn__G());
  check("fn__H", fn__H());
  check("fn__J", fn__J());
  check("fn__C", fn__C());
  check("fn__Q", fn__Q());
  check("fn__I", fn__I());
  check("fn__O", fn__O());
  check("fn__M", fn__M());
  check("fn__U", fn__U());
  check("fn__E", fn__E());
  check("fn__F", fn__F());
  check("fn_nl__D", fn_nl__D());
  check("fn_nl__S", fn_nl__S());
  check("fn_nl__A", fn_nl__A());
  check("fn_nl__B", fn_nl__B());
  check("fn_nl__V", fn_nl__V());
  check("fn_nl__W", fn_nl__W());
  check("fn_nl__G", fn_nl__G());
  check("fn_nl__H", fn_nl__H());
  check("fn_nl__J", fn_nl__J());
  check("fn_nl__C", fn_nl__C());
  check("fn_nl__Q", fn_nl__Q());
  check("fn_nl__I", fn_nl__I());
  check("fn_nl__O", fn_nl__O());
  check("fn_nl__M", fn_nl__M());
  check("fn_nl__U", fn_nl__U());
  check("fn_nl__E", fn_nl__E());
  check("fn_nl__F", fn_nl__F());
  check("body_inv__D", body_inv__D());
  check("body_inv__S", body_inv__S());
  check("body_inv__A", body_inv__A());
  check("body_inv__B", body_inv__B());
  check("body_inv__V", body_inv__V());
  check("body_inv__W", body_inv__W());
  check("body_inv__G", body_inv__G());
  check("body_inv__H", body_inv__H());
  check("body_inv__J", body_inv__J());
  check("body_inv__C", body_inv__C());
  check("body_inv__Q", body_inv__Q());
  check("body_inv__I", body_inv__I());
  check("body_inv__O", body_inv__O());
  check("body_inv__M", body_inv__M());
  check("body_inv__U", body_inv__U());
  check("body_inv__E", body_inv__E());
  check("body_inv__F", body_inv__F());
  check("body_inv_fn__D", body_inv_fn__D());
  check("body_inv_fn__S", body_inv_fn__S());
  check("body_inv_fn__A", body_inv_fn__A());
  check("body_inv_fn__B", body_inv_fn__B());
  check("body_inv_fn__V", body_inv_fn__V());
  check("body_inv_fn__W", body_inv_fn__W());
  check("body_inv_fn__G", body_inv_fn__G());
  check("body_inv_fn__H", body_inv_fn__H());
  check("body_inv_fn__J", body_inv_fn__J());
  check("body_inv_fn__C", body_inv_fn__C());
  check("body_inv_fn__Q", body_inv_fn__Q());
  check("body_inv_fn__I", body_inv_fn__I());
  check("body_inv_fn__O", body_inv_fn__O());
  check("body_inv_fn__M", body_inv_fn__M());
  check("body_inv_fn__U", body_inv_fn__U());
  check("body_inv_fn__E", body_inv_fn__E());
  check("body_inv_fn__F", body_inv_fn__F());
  check("twice2__D", twice2__D());
  check("twice2__S", twice2__S());
  check("twice2__A", twice2__A());
  check("twice2__B", twice2__B());
  check("twice2__V", twice2__V());
  check("twice2__W", twice2__W());
  check("twice2__G", twice2__G());
  check("twice2__H", twice2__H());
  check("twice2__J", twice2__J());
  check("twice2__C", twice2__C());
  check("twice2__Q", twice2__Q());
  check("twice2__I", twice2__I());
  check("twice2__O", twice2__O());
  check("twice2__M", twice2__M());
  check("twice2__U", twice2__U());
  check("twice2__E", twice2__E());
  check("twice2__F", twice2__F());
  check("twice1__D", twice1__D());
  check("twice1__S", twice1__S());
  check("twice1__A", twice1__A());
  check("twice1__B", twice1__B());
  check("twice1__V", twice1__V());
  check("twice1__W", twice1__W());
  check("twice1__G", twice1__G());
  check("twice1__H", twice1__H());
  check("twice1__J", twice1__J());
  check("twice1__C", twice1__C());
  check("twice1__Q", twice1__Q());
  check("twice1__I", twice1__I());
  check("twice1__O", twice1__O());
  check("twice1__M", twice1__M());
  check("twice1__U", twice1__U());
  check("twice1__E", twice1__E());
  check("twice1__F", twice1__F());
  check("alias__D", alias__D());
  check("alias__S", alias__S());
  check("alias__A", alias__A());
  check("alias__B", alias__B());
  check("alias__V", alias__V());
  check("alias__W", alias__W());
  check("alias__G", alias__G());
  check("alias__H", alias__H());
  check("alias__J", alias__J());
  check("alias__C", alias__C());
  check("alias__Q", alias__Q());
  check("alias__I", alias__I());
  check("alias__O", alias__O());
  check("alias__M", alias__M());
  check("alias__U", alias__U());
  check("alias__E", alias__E());
  check("alias__F", alias__F());
  check("alias_nl__D", alias_nl__D());
  check("alias_nl__S", alias_nl__S());
  check("alias_nl__A", alias_nl__A());
  check("alias_nl__B", alias_nl__B());
  check("alias_nl__V", alias_nl__V());
  check("alias_nl__W", alias_nl__W());
  check("alias_nl__G", alias_nl__G());
  check("alias_nl__H", alias_nl__H());
  check("alias_nl__J", alias_nl__J());
  check("alias_nl__C", alias_nl__C());
  check("alias_nl__Q", alias_nl__Q());
  check("alias_nl__I", alias_nl__I());
  check("alias_nl__O", alias_nl__O());
  check("alias_nl__M", alias_nl__M());
  check("alias_nl__U", alias_nl__U());
  check("alias_nl__E", alias_nl__E());
  check("alias_nl__F", alias_nl__F());
  check("stringize__D", stringize__D());
  check("stringize__S", stringize__S());
  check("stringize__A", stringize__A());
  check("stringize__B", stringize__B());
  check("stringize__V", stringize__V());
  check("stringize__W", stringize__W());
  check("stringize__G", stringize__G());
  check("stringize__H", stringize__H());
  check("stringize__J", stringize__J());
  check("stringize__C", stringize__C());
  check("stringize__Q", stringize__Q());
  check("stringize__I", stringize__I());
  check("stringize__O", stringize__O());
  check("stringize__M", stringize__M());
  check("stringize__U", stringize__U());
  check("stringize__E", stringize__E());
  check("stringize__F", stringize__F());
  check("head__D", head__D());
  check("head__S", head__S());
  check("head__A", head__A());
  check("head__B", head__B());
  check("head__V", head__V());
  check("head__W", head__W());
  check("head__G", head__G());
  check("head__H", head__H());
  check("head__J", head__J());
  check("head__C", head__C());
  check("head__Q", head__Q());
  check("head__I", head__I());
  check("head__O", head__O());
  check("head__M", head__M());
  check("head__U", head__U());
  check("head__E", head__E());
  check("head__F", head__F());
  check("head_nl__D", head_nl__D());
  check("head_nl__S", head_nl__S());
  check("head_nl__A", head_nl__A());
  check("head_nl__B", head_nl__B());
  check("head_nl__V", head_nl__V());
  check("head_nl__W", head_nl__W());
  check("head_nl__G", head_nl__G());
  check("head_nl__H", head_nl__H());
  check("head_nl__J", head_nl__J());
  check("head_nl__C", head_nl__C());
  check("head_nl__Q", head_nl__Q());
  check("head_nl__I", head_nl__I());
  check("head_nl__O", head_nl__O());
  check("head_nl__M", head_nl__M());
  check("head_nl__U", head_nl__U());
  check("head_nl__E", head_nl__E());
  check("head_nl__F", head_nl__F());
  check("paste_name__D", paste_name__D());
  check("paste_name__S", paste_name__S());
  check("paste_name__A", paste_name__A());
  check("paste_name__B", paste_name__B());
  check("paste_name__V", paste_name__V());
  check("paste_name__W", paste_name__W());
  check("paste_name__G", paste_name__G());
  check("paste_name__H", paste_name__H());
  check("paste_name__J", paste_name__J());
  check("paste_name__C", paste_name__C());
  check("paste_name__Q", paste_name__Q());
  check("paste_name__I", paste_name__I());
  check("paste_name__O", paste_name__O());
  check("paste_name__M", paste_name__M());
  check("paste_name__U", paste_name__U());
  check("paste_name__E", paste_name__E());
  check("paste_name__F", paste_name__F());
  check("defer__D", defer__D());
  check("defer__S", defer__S());
  check("defer__A", defer__A());
  check("defer__B", defer__B());
  check("defer__V", defer__V());
  check("defer__W", defer__W());
  check("defer__G", defer__G());
  check("defer__H", defer__H());
  check("defer__J", defer__J());
  check("defer__C", defer__C());
  check("defer__Q", defer__Q());
  check("defer__I", defer__I());
  check("defer__O", defer__O());
  check("defer__M", defer__M());
  check("defer__U", defer__U());
  check("defer__E", defer__E());
  check("defer__F", defer__F());
  check("vaopt__D", vaopt__D());
  check("vaopt__S", vaopt__S());
  check("vaopt__A", vaopt__A());
  check("vaopt__B", vaopt__B());
  check("vaopt__V", vaopt__V());
  check("vaopt__W", vaopt__W());
  check("vaopt__G", vaopt__G());
  check("vaopt__H", vaopt__H());
  check("vaopt__J", vaopt__J());
  check("vaopt__C", vaopt__C());
  check("vaopt__Q", vaopt__Q());
  check("vaopt__I", vaopt__I());
  check("vaopt__O", vaopt__O());
  check("vaopt__M", vaopt__M());
  check("vaopt__U", vaopt__U());
  check("vaopt__E", vaopt__E());
  check("vaopt__F", vaopt__F());
  check("pragma__D", pragma__D());
  check("pragma__S", pragma__S());
  check("pragma__A", pragma__A());
  check("pragma__B", pragma__B());
  check("pragma__V", pragma__V());
  check("pragma__W", pragma__W());
  check("pragma__G", pragma__G());
  check("pragma__H", pragma__H());
  check("pragma__J", pragma__J());
  check("pragma__C", pragma__C());
  check("pragma__Q", pragma__Q());
  check("pragma__I", pragma__I());
  check("pragma__O", pragma__O());
  check("pragma__M", pragma__M());
  check("pragma__U", pragma__U());
  check("pragma__E", pragma__E());
  check("pragma__F", pragma__F());
  check("comment__D", comment__D());
  check("comment__S", comment__S());
  check("comment__A", comment__A());
  check("comment__B", comment__B());
  check("comment__V", comment__V());
  check("comment__W", comment__W());
  check("comment__G", comment__G());
  check("comment__H", comment__H());
  check("comment__J", comment__J());
  check("comment__C", comment__C());
  check("comment__Q", comment__Q());
  check("comment__I", comment__I());
  check("comment__O", comment__O());
  check("comment__M", comment__M());
  check("comment__U", comment__U());
  check("comment__E", comment__E());
  check("comment__F", comment__F());
  check("splice__D", splice__D());
  check("splice__S", splice__S());
  check("splice__A", splice__A());
  check("splice__B", splice__B());
  check("splice__V", splice__V());
  check("splice__W", splice__W());
  check("splice__G", splice__G());
  check("splice__H", splice__H());
  check("splice__J", splice__J());
  check("splice__C", splice__C());
  check("splice__Q", splice__Q());
  check("splice__I", splice__I());
  check("splice__O", splice__O());
  check("splice__M", splice__M());
  check("splice__U", splice__U());
  check("splice__E", splice__E());
  check("splice__F", splice__F());
  check("splice_name__D", splice_name__D());
  check("splice_name__S", splice_name__S());
  check("splice_name__A", splice_name__A());
  check("splice_name__B", splice_name__B());
  check("splice_name__V", splice_name__V());
  check("splice_name__W", splice_name__W());
  check("splice_name__G", splice_name__G());
  check("splice_name__H", splice_name__H());
  check("splice_name__J", splice_name__J());
  check("splice_name__C", splice_name__C());
  check("splice_name__Q", splice_name__Q());
  check("splice_name__I", splice_name__I());
  check("splice_name__O", splice_name__O());
  check("splice_name__M", splice_name__M());
  check("splice_name__U", splice_name__U());
  check("splice_name__E", splice_name__E());
  check("splice_name__F", splice_name__F());
  check("tab__D", tab__D());
  check("tab__S", tab__S());
  check("tab__A", tab__A());
  check("tab__B", tab__B());
  check("tab__V", tab__V());
  check("tab__W", tab__W());
  check("tab__G", tab__G());
  check("tab__H", tab__H());
  check("tab__J", tab__J());
  check("tab__C", tab__C());
  check("tab__Q", tab__Q());
  check("tab__I", tab__I());
  check("tab__O", tab__O());
  check("tab__M", tab__M());
  check("tab__U", tab__U());
  check("tab__E", tab__E());
  check("tab__F", tab__F());
  check("outside_after__D", outside_after__D());
  check("outside_after__S", outside_after__S());
  check("outside_after__A", outside_after__A());
  check("outside_after__B", outside_after__B());
  check("outside_after__V", outside_after__V());
  check("outside_after__W", outside_after__W());
  check("outside_after__G", outside_after__G());
  check("outside_after__H", outside_after__H());
  check("outside_after__J", outside_after__J());
  check("outside_after__C", outside_after__C());
  check("outside_after__Q", outside_after__Q());
  check("outside_after__I", outside_after__I());
  check("outside_after__O", outside_after__O());
  check("outside_after__M", outside_after__M());
  check("outside_after__U", outside_after__U());
  check("outside_after__E", outside_after__E());
  check("outside_after__F", outside_after__F());
  check("part__D", part__D());
  check("part__S", part__S());
  check("part__A", part__A());
  check("part__B", part__B());
  check("part__V", part__V());
  check("part__W", part__W());
  check("part__G", part__G());
  check("part__H", part__H());
  check("part__J", part__J());
  check("part__C", part__C());
  check("part__Q", part__Q());
  check("part__I", part__I());
  check("part__O", part__O());
  check("part__M", part__M());
  check("part__U", part__U());
  check("part__E", part__E());
  check("part__F", part__F());
  check("cmd__D", cmd__D());
  check("cmd__S", cmd__S());
  check("cmd__A", cmd__A());
  check("cmd__B", cmd__B());
  check("cmd__V", cmd__V());
  check("cmd__W", cmd__W());
  check("cmd__G", cmd__G());
  check("cmd__H", cmd__H());
  check("cmd__J", cmd__J());
  check("cmd__C", cmd__C());
  check("cmd__Q", cmd__Q());
  check("cmd__I", cmd__I());
  check("cmd__O", cmd__O());
  check("cmd__M", cmd__M());
  check("cmd__U", cmd__U());
  check("cmd__E", cmd__E());
  check("cmd__F", cmd__F());
  check("hdrmacro__D", hdrmacro__D());
  check("hdrmacro__S", hdrmacro__S());
  check("hdrmacro__A", hdrmacro__A());
  check("hdrmacro__B", hdrmacro__B());
  check("hdrmacro__V", hdrmacro__V());
  check("hdrmacro__W", hdrmacro__W());
  check("hdrmacro__G", hdrmacro__G());
  check("hdrmacro__H", hdrmacro__H());
  check("hdrmacro__J", hdrmacro__J());
  check("hdrmacro__C", hdrmacro__C());
  check("hdrmacro__Q", hdrmacro__Q());
  check("hdrmacro__I", hdrmacro__I());
  check("hdrmacro__O", hdrmacro__O());
  check("hdrmacro__M", hdrmacro__M());
  check("hdrmacro__U", hdrmacro__U());
  check("hdrmacro__E", hdrmacro__E());
  check("hdrmacro__F", hdrmacro__F());
  check("in_lambda__D", in_lambda__D());
  check("in_lambda__S", in_lambda__S());
  check("in_lambda__A", in_lambda__A());
  check("in_lambda__B", in_lambda__B());
  check("in_lambda__V", in_lambda__V());
  check("in_lambda__W", in_lambda__W());
  check("in_lambda__G", in_lambda__G());
  check("in_lambda__H", in_lambda__H());
  check("in_lambda__J", in_lambda__J());
  check("in_lambda__C", in_lambda__C());
  check("in_lambda__Q", in_lambda__Q());
  check("in_lambda__I", in_lambda__I());
  check("in_lambda__O", in_lambda__O());
  check("in_lambda__M", in_lambda__M());
  check("in_lambda__U", in_lambda__U());
  check("in_lambda__E", in_lambda__E());
  check("in_lambda__F", in_lambda__F());
  check("call_open", call_open());
  check("call_open_nl", call_open_nl());
  check("callee_out", callee_out());
  check("callee_mac", callee_mac());
  check("paste_callee", paste_callee());
  check("paste_call", paste_call());
  check("paste_builtin", paste_builtin());
  check("paste_in_mac", paste_in_mac());
  check("conv_arg_mac", conv_arg_mac());
  check("conv_strz", conv_strz());
  check("conv_strz_nl", conv_strz_nl());
  check("strz_call", strz_call());
  check("ctor_arg", ctor_arg());
  check("ctor_id", ctor_id());
  check("member_obj_mac", member_obj_mac());
  check("member_name_mac", member_name_mac());
  check("tpos_id", tpos_id());
  check("tpos_arg_mac", tpos_arg_mac());
  check("lam_def", lam_def());
  check("lam_def_nomac", lam_def_nomac());
  check("lam_def_out", lam_def_out());
  check("hinl", hinl());
  check("hinl2", hinl2());
  check("hinl_id", hinl_id());
  check("args_multi", args_multi());
  check("ctor_brace", ctor_brace());
  check("agg_brace_mac", agg_brace_mac());
  check("agg_open_mac", agg_open_mac());
  check("agg_open_mac2", agg_open_mac2());
  check("paren_agg", paren_agg());
  check("t1", t1());
  check("t2", t2());
  check("t3", t3());
  check("t4", t4());
  check("t5", t5());
  check("t6", t6());
  check("t7", t7());
  check("t8", t8());
  check("t_esc", t_esc());
  check("macctor", macctor());
  check("incls", incls());
  check("inclsl", inclsl());
  check("inagl", inagl());
  check("inag", inag());
  check("inag_id", inag_id());
  check("line_dir", line_dir());
  check("line_dirD", line_dirD());
  check("marker", marker());
  check("markerD", markerD());
  check("line_mid", line_mid());
  check("line_mid2", line_mid2());
  check("line_midS", line_midS());
}
