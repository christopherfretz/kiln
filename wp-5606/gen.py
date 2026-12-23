# writes p/<name>.cpp; run: python3 gen.py
import os
D='constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }\n'
H='constexpr int f(int);\n'
INJ='''struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
'''
M='int main(){ return g(); }\n'
P={}
def o(n,body,pre='',post='',main=M,h=H,d=D): P[n]=h+pre+'int g(){ '+body+' }\n'+d+post+main
def t(n,body,pre='',late=False,h=H,d=D):
    T='template<class T> auto sl(){ '+body+' }\n'; X='int x=sizeof(sl<int>());\n'
    P[n]=h+pre+T+(d+X if late else X+d)+'int main(){ return sl<int>(); }\n'
# --- A: the brief's table
o('o_ac','const int v=f(0); return +v;')
t('t_ac','const int v=f(T()); return +v;')
t('t_lac','return []{ const int v=f(T()); return +v; }();')
t('t_ref','const int& v=f(T()); return +v;')
o('o_sc','static const int v=f(0); return +v;')
t('t_sc','static const int v=f(T()); return +v;')
o('o_s','static int v=f(0); return v;')
o('o_tl','thread_local int v=f(0); return v;')
t('t_s','static int v=f(T()); return v;')
t('t_tl','thread_local int v=f(T()); return v;')
t('t_lam','return []{ static int v=f(T()); return v; }();')
t('t_late','const int v=f(T()); return +v;',late=True)
# --- B: how the local is read
o('r_plain','const int v=f(0); return v;')
o('r_ptr','const int v=f(0); const int*p=&v; return *p;')
o('r_ref','const int v=f(0); const int&r=v; return r;')
o('r_chain','const int v=f(0); const int w=v; return w;')
o('r_nonconst','int v=f(0); return v;')
o('r_volatile','const volatile int v=f(0); return v;')
o('r_double','const double v=f(0); return (int)v;')
o('r_ptrconst','const int*const v=pick(0); return *v;',pre='extern const int a30,a55; constexpr const int* pick(int);\n',post='extern const int a30=30,a55=55; constexpr const int* pick(int){ return __builtin_is_constant_evaluated()?&a30:&a55; }\n')
o('r_refstatic','const int& v=pick(0); return v;',pre='extern const int a30,a55; constexpr const int& pick(int);\n',post='extern const int a30=30,a55=55; constexpr const int& pick(int){ return __builtin_is_constant_evaluated()?a30:a55; }\n')
o('r_enum','const E v=e(0); return +v;',pre='enum E{E30=30,E55=55}; constexpr E e(int);\n',post='constexpr E e(int){ return __builtin_is_constant_evaluated()?E30:E55; }\n')
o('r_bool','const bool v=b(0); return v?30:55;',pre='constexpr bool b(int);\n',post='constexpr bool b(int){ return __builtin_is_constant_evaluated(); }\n')
o('r_cond','if(const int v=f(0)) return +v; return 1;')
o('r_for','for(const int v=f(0);;) return +v;')
o('r_static_const_ptr','static const int v=f(0); const int*p=&v; return *p;')
o('r_agg','const P v=mk(0); return v.x;',pre='struct P{int x;}; constexpr P mk(int);\n',post='constexpr P mk(int){ return {__builtin_is_constant_evaluated()?30:55}; }\n')
o('r_agg_list','const P v={f(0)}; return v.x;',pre='struct P{int x;};\n')
o('r_agg_nc','P v={f(0)}; return v.x;',pre='struct P{int x;};\n')
o('r_arr','const int v[2]={f(0),1}; return v[0];')
o('r_sb','const auto [a]=mk(0); return a;',pre='struct P{int x;}; constexpr P mk(int);\n',post='constexpr P mk(int){ return {__builtin_is_constant_evaluated()?30:55}; }\n')
o('r_sb_arr','const int s[1]={f(0)}; const auto [a]=s; return a;')
P['r_inline']=H+'inline int g(){ const int v=f(0); return +v; }\n'+D+M
P['r_inline_agg']=H+'struct P{int x;}; constexpr P mk(int);\ninline int g(){ const P v=mk(0); return v.x; }\nconstexpr P mk(int){ return {__builtin_is_constant_evaluated()?30:55}; }\n'+D+M
P['r_cxfn']=H+'constexpr int g(){ const int v=f(0); return +v; }\n'+D+'static_assert(g()==30);\nint main(){ return g(); }\n'
# captures
o('c_cap','const int v=f(0); auto l=[=]{ return +v; }; return sizeof(l)==1?1:l();')
o('c_capref','const int v=f(0); auto l=[&]{ return +v; }; return sizeof(l)==1?1:l();')
o('c_nocap','const int v=f(0); auto l=[]{ return +v; }; return l();')
o('c_localclass','const int v=f(0); struct L{ int m(){ return +v; } }; return L().m();')
o('c_gen','const int v=f(0); auto l=[=](auto){ return +v; }; return sizeof(l)==1?1:l(0);')
# front end uses, nothing defined between
o('u_vla','const int v=f(0); int a[v]; return sizeof a/sizeof *a;')
o('u_sassert','const int v=f(0); static_assert(v==30); return +v;')
o('u_targ','const int v=f(0); return I<v>::m;',pre='template<int N> struct I{ static constexpr int m=N; };\n')
o('u_case','const int v=f(0); switch(30){ case v: return 30; } return 55;')
o('u_enumtor','const int v=f(0); enum{ K=v }; return K;')
o('u_bcp','const int v=f(0); return __builtin_constant_p(v)?30:55;')
o('u_constexpr','const int v=f(0); constexpr int w=v; return w;')
t('ut_vla','const int v=f(T()); int a[v]; return sizeof a/sizeof *a;')
t('ut_sassert','const int v=f(T()); static_assert(v==30); return +v;')
o('u_cxvar','constexpr int v=f(0); return v;')
# --- D: definition arrives between declaration and use (friend injection)
def m(n,body): P[n]=INJ+'int g(){ const int v=flag(Tag{}); Inj<int> inj; (void)inj; '+body+' }\n'+M
m('m_read','return +v;')
m('m_vla','int a[v]; return sizeof a/sizeof *a;')
m('m_sassert','static_assert(v==30); return +v;')
m('m_targ','return I<v>::m;'); P['m_targ']='template<int N> struct I{ static constexpr int m=N; };\n'+P['m_targ']
m('m_case','switch(30){ case v: return 30; } return 55;')
m('m_constexpr','constexpr int w=v; return w;')
m('m_cap','auto l=[=]{ return +v; }; return sizeof(l)==1?1:l();')
m('m_nocap','auto l=[]{ return +v; }; return l();')
m('m_localclass','struct L{ int m(){ return +v; } }; return L().m();')
m('m_narrow','char c{v}; return c;')
m('m_bcp','return __builtin_constant_p(v)?30:55;')
P['m_ref']=INJ+'''struct A{ static constexpr int s=30; };
struct Tag2 { friend constexpr const int& rflag(Tag2); };
extern const int a30,a55;
template <class T> struct Inj2 { friend constexpr const int& rflag(Tag2) { return __builtin_is_constant_evaluated()?a30:a55; } };
int g(){ const int& v=rflag(Tag2{}); Inj2<int> i; (void)i; auto l=[=]{ return +v; }; return sizeof(l)==1?1:l(); }
extern const int a30=30,a55=55;
'''+M
P['m_static']=INJ+'int g(){ static const int v=flag(Tag{}); Inj<int> inj; (void)inj; int a[v]; return sizeof a/sizeof *a; }\n'+M
P['m_after']=INJ+'int g(){ Inj<int> inj; (void)inj; const int v=flag(Tag{}); int a[v]; return sizeof a/sizeof *a; }\n'+M
P['m_narrow_now']=INJ+'int g(){ char c{flag(Tag{})}; Inj<int> inj; (void)inj; return c; }\n'+M
# --- C: what is defined later
IC='const int v=__builtin_is_constant_evaluated()?%s:55; return +v;'
P['e_var']='extern const int late;\nint g(){ '+IC%'late'+' }\nconst int late=30;\n'+M
P['e_var_cx']='struct S{ static const int m; };\nint g(){ '+IC%'S::m'+' }\nconstexpr int S::m=30;\n'+M
P['e_sdm']='struct S{ static const int m; };\nint g(){ '+IC%'S::m'+' }\nconst int S::m=30;\n'+M
P['e_sdm_t']='template<class T> struct S{ static const int m; };\nint g(){ '+IC%'S<int>::m'+' }\ntemplate<class T> const int S<T>::m=30;\n'+M
P['e_vt']='template<class T> extern const int vt;\nint g(){ '+IC%'vt<int>'+' }\ntemplate<class T> const int vt=30;\n'+M
P['e_vt_now']='template<class T> const int vt=30;\nint g(){ '+IC%'vt<int>'+' }\n'+M
P['e_cxobj']='struct Q{int q;}; extern const Q late;\nint g(){ '+IC%'late.q'+' }\nconstexpr Q late{30};\n'+M
P['e_class']='struct C; extern C c; extern int i;\nint g(){ const int v=__builtin_is_constant_evaluated()?((void*)&c==(void*)&i?1:30):55; return +v; }\nstruct C{ int m; }; C c; int i;\n'+M
P['e_class_now']='struct C{ int m; }; extern C c; extern int i;\nint g(){ const int v=__builtin_is_constant_evaluated()?((void*)&c==(void*)&i?1:30):55; return +v; }\nC c; int i;\n'+M
P['e_friend']=INJ+'int g(){ const int v=flag(Tag{}); return +v; }\nint z=sizeof(Inj<int>);\n'+M
P['e_ctor']='struct P{ int x; constexpr P(int); constexpr operator int() const { return x; } };\nint g(){ const int v=P(0); return +v; }\nconstexpr P::P(int):x(__builtin_is_constant_evaluated()?30:55){}\n'+M
P['e_method']='struct P{ constexpr int f(int) const; };\nint g(){ const int v=P().f(0); return +v; }\nconstexpr int P::f(int) const { return __builtin_is_constant_evaluated()?30:55; }\n'+M
P['e_fnt']='template<class T> constexpr int f(T);\nint g(){ const int v=f(0); return +v; }\ntemplate<class T> constexpr int f(T){ return __builtin_is_constant_evaluated()?30:55; }\n'+M
P['e_trans']=H+'constexpr int h(int a){ return f(a); }\nint g(){ const int v=h(0); return +v; }\n'+D+M
P['e_inclass']='struct S{ static int g(){ const int v=f(0); return +v; }\n static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } };\nint main(){ return S::g(); }\n'
P['e_inclass_before']='struct S{ static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }\n static int g(){ const int v=f(0); return +v; } };\nint main(){ return S::g(); }\n'
P['e_inclass_t']='template<class T> struct S{ static int g(){ const int v=f(T()); return +v; }\n static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } };\nint main(){ return S<int>::g(); }\n'
P['e_inclass_sassert']='struct S{ static int g(){ const int v=f(0); static_assert(v==30); return +v; }\n static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } };\nint main(){ return S::g(); }\n'
P['e_inclass_ctor']='struct S{ int x; int g(){ const int v=S(0).x; return +v; }\n constexpr S(int):x(__builtin_is_constant_evaluated()?30:55){} };\nint main(){ return S(1).g(); }\n'
P['e_fn_template_ord']=H+'template<class T> int sl(){ const int v=f(T()); return +v; }\nint y=0; int g(){ return sl<int>(); }\n'+D+M
P['e_cxlambda']='struct S{ int g(){ const int v=[]{ return f(0); }(); return +v; }\n static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } };\nint main(){ return S().g(); }\n'
# --- narrowing
o('n_char','char c{f(0)}; return c;')
t('nt_char','char c{f(T())}; return c;')
t('nt_char_late','char c{f(T())}; return c;',late=True)
o('n_constchar','const char c{f(0)}; return c;')
P['n_friend']=INJ+'int g(){ char c{flag(Tag{})}; return c; }\nint z=sizeof(Inj<int>);\n'+M
# --- is_constant_evaluated in the initializer
P['i_bi']='int g(){ const int v=__builtin_is_constant_evaluated()?30:55; return +v; }\n'+M
P['i_std']='#include <type_traits>\nint g(){ const int v=std::is_constant_evaluated()?30:55; return +v; }\n'+M
P['i_nonconst']='int g(){ int x=30; const int v=__builtin_is_constant_evaluated()?x:55; return +v; }\n'+M
P['i_std_f']='#include <type_traits>\nconstexpr int f(int);\nint g(){ const int v=std::is_constant_evaluated()?f(0):55; return +v; }\nconstexpr int f(int){ return std::is_constant_evaluated()?30:56; }\n'+M
P['i_ifce']='constexpr int f(int);\nint g(){ const int v=[]{ if (__builtin_is_constant_evaluated()) return f(0); return 55; }(); return +v; }\nconstexpr int f(int){ return 30; }\n'+M
# --- adjacent: other folds of the prepass that see later definitions
o('x_bcp','return __builtin_constant_p(f(0))?30:55;')
o('x_if','if(f(0)==55) return 55; return 30;')
for n,s in P.items(): open('p/'+n+'.cpp','w').write(s)
open('order.txt','w').write('\n'.join(P)+'\n')
print(len(P))
