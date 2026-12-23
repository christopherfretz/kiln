// Automatic variables initialized from something defined later in the unit
// (WP-5606): the initializer is a constant only with what is defined at the
// declaration (at the instantiation, in a template), so each of these is
// stored at run time as clang stores it, and the ones named `*_now` or
// `*_late` are folded. One namespace for each program, closed before the
// later definition: clang emits nothing inside one (spec/ast.md §9.2).
namespace o_ac {
constexpr int f(int); int g(){ const int v=f(0); return +v; }
}
namespace o_ac {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int run(){ return g(); }
}
namespace t_ac {
constexpr int f(int); template<class T> auto sl(){ const int v=f(T()); return +v; } int x=sizeof(sl<int>());
}
namespace t_ac {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int run(){ return sl<int>(); }
}
namespace t_lac {
constexpr int f(int); template<class T> auto sl(){ auto l=[]{ const int v=f(T()); return +v; }; return l(); } int x=sizeof(sl<int>());
}
namespace t_lac {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int run(){ return sl<int>(); }
}
namespace t_ref {
constexpr int f(int); template<class T> auto sl(){ const int& v=f(T()); return +v; } int x=sizeof(sl<int>());
}
namespace t_ref {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int run(){ return sl<int>(); }
}
namespace t_late {
constexpr int f(int); template<class T> auto sl(){ static int v=f(T()); return v; }
}
namespace t_late {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int run(){ return sl<int>(); }
}
namespace r_plain {
constexpr int f(int);
int g(){ const int v=f(0); return v; }
}
namespace r_plain {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int run(){ return g(); }
}
namespace r_ptr {
constexpr int f(int);
int g(){ const int v=f(0); const int*p=&v; return *p; }
}
namespace r_ptr {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int run(){ return g(); }
}
namespace r_ref {
constexpr int f(int);
int g(){ const int v=f(0); const int&r=v; return r; }
}
namespace r_ref {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int run(){ return g(); }
}
namespace r_chain {
constexpr int f(int);
int g(){ const int v=f(0); const int w=v; return w; }
}
namespace r_chain {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int run(){ return g(); }
}
namespace r_nonconst {
constexpr int f(int);
int g(){ int v=f(0); return v; }
}
namespace r_nonconst {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int run(){ return g(); }
}
namespace r_volatile {
constexpr int f(int);
int g(){ const volatile int v=f(0); return v; }
}
namespace r_volatile {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int run(){ return g(); }
}
namespace r_refstatic {
constexpr int f(int);
extern const int a30,a55; constexpr const int& pick(int);
int g(){ const int& v=pick(0); return v; }
}
namespace r_refstatic {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
extern const int a30=30,a55=55; constexpr const int& pick(int){ return __builtin_is_constant_evaluated()?a30:a55; }
int run(){ return g(); }
}
namespace r_enum {
constexpr int f(int);
enum E{E30=30,E55=55}; constexpr E e(int);
int g(){ const E v=e(0); return +v; }
}
namespace r_enum {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
constexpr E e(int){ return __builtin_is_constant_evaluated()?E30:E55; }
int run(){ return g(); }
}
namespace r_bool {
constexpr int f(int);
constexpr bool b(int);
int g(){ const bool v=b(0); return v?30:55; }
}
namespace r_bool {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
constexpr bool b(int){ return __builtin_is_constant_evaluated(); }
int run(){ return g(); }
}
namespace r_inline {
constexpr int f(int);
inline int g(){ const int v=f(0); return +v; }
}
namespace r_inline {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int run(){ return g(); }
}
namespace r_inline_agg {
constexpr int f(int);
struct P{int x;}; constexpr P mk(int);
inline int g(){ const P v=mk(0); return v.x; }
constexpr P mk(int){ return {__builtin_is_constant_evaluated()?30:55}; }
}
namespace r_inline_agg {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int run(){ return g(); }
}
namespace r_cxfn {
constexpr int f(int);
constexpr int g(){ const int v=f(0); return +v; }
}
namespace r_cxfn {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
static_assert(g()==30);
int run(){ return g(); }
}
namespace c_cap {
constexpr int f(int);
int g(){ const int v=f(0); auto l=[=]{ return +v; }; return sizeof(l)==1?1:l(); }
}
namespace c_cap {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int run(){ return g(); }
}
namespace c_capref {
constexpr int f(int);
int g(){ const int v=f(0); auto l=[&]{ return +v; }; return sizeof(l)==1?1:l(); }
}
namespace c_capref {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int run(){ return g(); }
}
namespace c_gen {
constexpr int f(int);
int g(){ const int v=f(0); auto l=[=](auto){ return +v; }; return sizeof(l)==1?1:l(0); }
}
namespace c_gen {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int run(){ return g(); }
}
namespace u_vla {
constexpr int f(int);
int g(){ const int v=f(0); int a[v]; return sizeof a/sizeof *a; }
}
namespace u_vla {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int run(){ return g(); }
}
namespace u_bcp {
constexpr int f(int);
int g(){ const int v=f(0); return __builtin_constant_p(v)?30:55; }
}
namespace u_bcp {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int run(){ return g(); }
}
namespace ut_vla {
constexpr int f(int);
template<class T> auto sl(){ const int v=f(T()); int a[v]; return sizeof a/sizeof *a; }
int x=sizeof(sl<int>());
}
namespace ut_vla {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int run(){ return sl<int>(); }
}
namespace m_read {
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ const int v=flag(Tag{}); Inj<int> inj; (void)inj; return +v; }
int run(){ return g(); }
}
namespace m_vla {
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ const int v=flag(Tag{}); Inj<int> inj; (void)inj; int a[v]; return sizeof a/sizeof *a; }
int run(){ return g(); }
}
namespace m_cap {
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ const int v=flag(Tag{}); Inj<int> inj; (void)inj; auto l=[=]{ return +v; }; return sizeof(l)==1?1:l(); }
int run(){ return g(); }
}
namespace m_bcp {
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ const int v=flag(Tag{}); Inj<int> inj; (void)inj; return __builtin_constant_p(v)?30:55; }
int run(){ return g(); }
}
namespace m_ref {
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
struct A{ static constexpr int s=30; };
struct Tag2 { friend constexpr const int& rflag(Tag2); };
extern const int a30,a55;
template <class T> struct Inj2 { friend constexpr const int& rflag(Tag2) { return __builtin_is_constant_evaluated()?a30:a55; } };
int g(){ const int& v=rflag(Tag2{}); Inj2<int> i; (void)i; auto l=[=]{ return +v; }; return sizeof(l)==1?1:l(); }
extern const int a30=30,a55=55;
int run(){ return g(); }
}
namespace m_after {
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ Inj<int> inj; (void)inj; const int v=flag(Tag{}); int a[v]; return sizeof a/sizeof *a; }
int run(){ return g(); }
}
namespace e_var {
extern const int late;
int g(){ const int v=__builtin_is_constant_evaluated()?late:55; return +v; }
const int late=30;
int run(){ return g(); }
}
namespace e_var_cx {
struct S{ static const int m; };
int g(){ const int v=__builtin_is_constant_evaluated()?S::m:55; return +v; }
constexpr int S::m=30;
int run(){ return g(); }
}
namespace e_sdm {
struct S{ static const int m; };
int g(){ const int v=__builtin_is_constant_evaluated()?S::m:55; return +v; }
const int S::m=30;
int run(){ return g(); }
}
namespace e_sdm_t {
template<class T> struct S{ static const int m; };
int g(){ const int v=__builtin_is_constant_evaluated()?S<int>::m:55; return +v; }
template<class T> const int S<T>::m=30;
int run(){ return g(); }
}
namespace e_vt {
template<class T> extern const int vt;
int g(){ const int v=__builtin_is_constant_evaluated()?vt<int>:55; return +v; }
template<class T> const int vt=30;
int run(){ return g(); }
}
namespace e_vt_now {
template<class T> const int vt=30;
int g(){ const int v=__builtin_is_constant_evaluated()?vt<int>:55; return +v; }
int run(){ return g(); }
}
namespace e_cxobj {
struct Q{int q;}; extern const Q late;
int g(){ const int v=__builtin_is_constant_evaluated()?late.q:55; return +v; }
constexpr Q late{30};
int run(){ return g(); }
}
namespace e_class {
struct C; extern C c; extern int i;
int g(){ const int v=__builtin_is_constant_evaluated()?((void*)&c==(void*)&i?1:30):55; return +v; }
struct C{ int m; }; C c; int i;
int run(){ return g(); }
}
namespace e_class_now {
struct C{ int m; }; extern C c; extern int i;
int g(){ const int v=__builtin_is_constant_evaluated()?((void*)&c==(void*)&i?1:30):55; return +v; }
C c; int i;
int run(){ return g(); }
}
namespace e_friend {
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ const int v=flag(Tag{}); return +v; }
int z=sizeof(Inj<int>);
int run(){ return g(); }
}
namespace e_ctor {
struct P{ int x; constexpr P(int); constexpr operator int() const { return x; } };
int g(){ const int v=P(0); return +v; }
constexpr P::P(int):x(__builtin_is_constant_evaluated()?30:55){}
int run(){ return g(); }
}
namespace e_method {
struct P{ constexpr int f(int) const; };
int g(){ const int v=P().f(0); return +v; }
constexpr int P::f(int) const { return __builtin_is_constant_evaluated()?30:55; }
int run(){ return g(); }
}
namespace e_fnt {
template<class T> constexpr int f(T);
int g(){ const int v=f(0); return +v; }
template<class T> constexpr int f(T){ return __builtin_is_constant_evaluated()?30:55; }
int run(){ return g(); }
}
namespace e_trans {
constexpr int f(int);
constexpr int h(int a){ return f(a); }
int g(){ const int v=h(0); return +v; }
}
namespace e_trans {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int run(){ return g(); }
}
namespace e_inclass {
struct S{ static int g(){ const int v=f(0); return +v; }
 static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } };
int run(){ return S::g(); }
}
namespace e_inclass_before {
struct S{ static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
 static int g(){ const int v=f(0); return +v; } };
int run(){ return S::g(); }
}
namespace e_inclass_t {
template<class T> struct S{ static int g(){ const int v=f(T()); return +v; }
 static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } };
int run(){ return S<int>::g(); }
}
namespace e_inclass_ctor {
struct S{ int x; int g(){ const int v=S(0).x; return +v; }
 constexpr S(int):x(__builtin_is_constant_evaluated()?30:55){} };
int run(){ return S(1).g(); }
}
namespace e_fn_template_ord {
constexpr int f(int);
template<class T> int sl(){ const int v=f(T()); return +v; }
int y=0; int g(){ return sl<int>(); }
}
namespace e_fn_template_ord {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int run(){ return g(); }
}
namespace e_cxlambda {
struct S{ int g(){ const int v=[]{ return f(0); }(); return +v; }
 static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } };
int run(){ return S().g(); }
}
namespace nt_char_late {
constexpr int f(int);
template<class T> auto sl(){ char c{f(T())}; return c; }
}
namespace nt_char_late {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int x=sizeof(sl<int>());
int run(){ return sl<int>(); }
}
namespace i_bi {
int g(){ const int v=__builtin_is_constant_evaluated()?30:55; return +v; }
int run(){ return g(); }
}
namespace i_nonconst {
int g(){ int x=30; const int v=__builtin_is_constant_evaluated()?x:55; return +v; }
int run(){ return g(); }
}
namespace r_ref_member {
struct S{ int a30=30,a55=55; }; extern S s; constexpr int& pick(int);
int g(){ int& v=pick(0); return v; }
}
namespace r_ref_member {
constexpr int& pick(int){ return __builtin_is_constant_evaluated()?s.a30:s.a55; }
S s;
int run(){ return g(); }
}
namespace c_init {
constexpr int f(int);
int g(){ auto l=[v=f(0)]{ return v; }; return l(); }
}
namespace c_init {
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int run(){ return g(); }
}
namespace e_lambda_late {
struct S{ int g(){ auto l=[]{ const int v=f(0); return +v; }; return l(); }
 static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } };
int run(){ return S().g(); }
}
namespace e_friend_inclass {
struct S{ friend int g(){ const int v=S::f(0); return +v; }
 static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } };
int g();
int run(){ return g(); }
}
namespace e_inclass_sdm {
struct S{ static int g(){ const int v=__builtin_is_constant_evaluated()?k:55; return +v; }
 static constexpr int k=30; };
int run(){ return S::g(); }
}
namespace e_inclass_dflt {
struct S{ static int g(){ const int v=S{}.m; return +v; }
 int m=__builtin_is_constant_evaluated()?30:55; };
int run(){ return S::g(); }
}
namespace e_defctor {
struct S{ static int g(){ const int v=S().m; return +v; }
 constexpr S():m(__builtin_is_constant_evaluated()?30:55){} int m; };
int run(){ return S::g(); }
}
namespace e_member_later_ool {
struct S{ constexpr int size() const; int g() const { const int v=S().size(); return +v; } };
constexpr int S::size() const { return __builtin_is_constant_evaluated()?30:55; }
int run(){ return S().g(); }
}
// The bound of an array may come later too: the offset is a constant.
namespace u_bound {
extern int a[];
long g(){ const long v=&a[2]-&a[0]; return v; }
template<class T> T sl(){ const T v=&a[3]-&a[0]; return v; }
long x=sizeof(sl<long>());
}
namespace u_bound {
int a[4]={0,0,7,0};
long run(){ return g()+sl<long>(); }
}
