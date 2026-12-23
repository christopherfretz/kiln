# When a static initializer is judged: 80 programs, clang 22 / clang 19 / g++ 14 / kiln

## Appendix A: list (b) with every answer (can be forwarded alone)

Exit codes: clang 22 / clang 19 / g++ 14, then kiln at 22 with the facts option off / on (19 is identical). IR: static data at `-O0` with linkage and alignment dropped, then the number of dynamic initializer functions and guards; clang 19 = clang 22 throughout. Fact: today -> proposed. `x` = the kiln answer differs from clang 22.

### h01_static
```
constexpr int f(int);
int g(){ static int v=f(0); return v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZZ1gvE1v=global i32 0 [0 dynamic init guard1]`
- kiln: `_ZZ1gvE1v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### h02_thread_local
```
constexpr int f(int);
int g(){ thread_local int v=f(0); return v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZZ1gvE1v=global i32 0 [0 dynamic init guard1]`
- kiln: `_ZZ1gvE1v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### h03_static_const
```
constexpr int f(int);
int g(){ static const int v=f(0); return v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 55 / 55; prototype 55
- clang: `_ZZ1gvE1v=global i32 0 [0 dynamic init guard1]`
- kiln: `_ZZ1gvE1v=constant i32 30 [0 dynamic init]`
- kiln, facts on: `_ZZ1gvE1v=constant i32 55 [0 dynamic init]`
- fact: v early-static -> dynamic
### h03b_static_const_addr
```
constexpr int f(int);
int g(){ static const int v=f(0); return *&v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 55; prototype 55
- clang: `_ZZ1gvE1v=global i32 0 [0 dynamic init guard1]`
- kiln: `_ZZ1gvE1v=constant i32 30 [0 dynamic init]`
- kiln, facts on: `_ZZ1gvE1v=constant i32 55 [0 dynamic init]`
- fact: v early-static -> dynamic
### h04_tmpl_static
```
constexpr int f(int);
template<class T> auto sl(){ static int v=f(T()); return v; }
int x=sizeof(sl<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 55 [0 dynamic init]`
- kiln: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 30 [0 dynamic init]`
- fact: x constant, v constant -> early-static
### h05_tmpl_thread_local
```
constexpr int f(int);
template<class T> auto sl(){ thread_local int v=f(T()); return v; }
int x=sizeof(sl<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 55 [0 dynamic init]`
- kiln: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 30 [0 dynamic init]`
- fact: x constant, v constant -> early-static
### h06_tmpl_lambda_static
```
constexpr int f(int);
template<class T> auto sl(){ return []{ static int v=f(T()); return v; }(); }
int x=sizeof(sl<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `x=global i32 4; _ZZZ2slIiEDavENKUlvE_clEvE1v=global i32 55 [0 dynamic init]`
- kiln: `x=global i32 4; _ZZZ2slIiEDavENKUlvE_clEvE1v=global i32 30 [0 dynamic init]`
- fact: x constant, v constant -> early-static
### h07_tmpl_static_const
```
constexpr int f(int);
template<class T> auto sl(){ static const int v=f(T()); return *&v; }
int x=sizeof(sl<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 55; prototype 55
- clang: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 0 [0 dynamic init guard1]`
- kiln: `x=global i32 4; _ZZ2slIiEDavE1v=constant i32 30 [0 dynamic init]`
- kiln, facts on: `x=global i32 4; _ZZ2slIiEDavE1v=constant i32 55 [0 dynamic init]`
- fact: x constant, v early-static
### h08_inline_fn_static
```
constexpr int f(int);
inline int g(){ static int v=f(0); return v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZZ1gvE1v=global i32 55 [0 dynamic init]`
- kiln: `_ZZ1gvE1v=global i32 30 [0 dynamic init]`
- fact: v constant -> early-static
### h09_static_fn_static
```
constexpr int f(int);
static int g(){ static int v=f(0); return v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZZL1gvE1v=global i32 55 [0 dynamic init]`
- kiln: `_ZZL1gvE1v=global i32 30 [0 dynamic init]`
- fact: v constant -> early-static
### h10_member_of_spec
```
constexpr int f(int);
template<class T> struct C{ auto s(){ static int v=f(T()); return v; } };
int x=sizeof(C<int>{}.s());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return C<int>{}.s(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `x=global i32 4; _ZZN1CIiE1sEvE1v=global i32 55 [0 dynamic init]`
- kiln: `x=global i32 4; _ZZN1CIiE1sEvE1v=global i32 30 [0 dynamic init]`
- fact: x constant, v constant -> early-static
### h11_member_inline_class
```
constexpr int f(int);
struct C{ int s(){ static int v=f(0); return v; } };
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return C{}.s(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZZN1C1sEvE1v=global i32 55 [0 dynamic init]`
- kiln: `_ZZN1C1sEvE1v=global i32 30 [0 dynamic init]`
- fact: v constant -> early-static
### h12_static_ref
```
constexpr int f(int);
int g(){ static const int& v=f(0); return v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZZ1gvE1v=global ptr null; _ZGRZ1gvE1v_=global i32 0 [0 dynamic init guard1]`
- kiln: `_ZZ1gvE1v=constant ptr @_ZGRZ1gvE1v_; _ZGRZ1gvE1v_=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### h13_ns_lambda_static
```
constexpr int f(int);
int (*p)() = []{ static int v=f(0); return v; };
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return p(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `p=global ptr @"_ZN3$_08__invokeEv"; "_ZZNK3$_0clEvE1v"=global i32 55 [0 dynamic init]`
- kiln: `p=global ptr @"_ZN3$_08__invokeEv"; "_ZZNK3$_0clEvE1v"=global i32 30 [0 dynamic init]`
- fact: p constant, v constant -> early-static
### h14_tmpl_late_control
```
constexpr int f(int);
template<class T> auto sl(){ static int v=f(T()); return v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int x=sizeof(sl<int>());
int main(){ return sl<int>(); }
```
- exit: 30 / 30 / 30; kiln 30 / 30; prototype 30
- clang: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 30 [0 dynamic init]`
- kiln: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 30 [0 dynamic init]`
- fact: x constant, v constant
### h15_tmpl_int_ret
```
constexpr int f(int);
template<class T> int sl(){ static int v=f(T()); return v; }
int x=sl<int>();
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return sl<int>(); }
```
- exit: 30 / 30 / 30; kiln 30 / 30; prototype 30
- clang: `x=global i32 0; _ZZ2slIiEivE1v=global i32 30 [1 dynamic init]`
- kiln: `x=global i32 0; _ZZ2slIiEivE1v=global i32 30 [1 dynamic init]`
- fact: x dynamic, v constant
### h16_static_agg
```
constexpr int f(int);
struct A{int a,b;}; int g(){ static A v={f(0),0}; return v.a; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZZ1gvE1v=global %struct.A zeroinitializer [0 dynamic init guard1]`
- kiln: `_ZZ1gvE1v=global %struct.A { i32 30, i32 0 } [0 dynamic init]`
- fact: v constant -> dynamic
### n01_program1
```
constexpr int f();
int v = f();
constexpr int f() { return 1; }
int main() { return v; }
```
- exit: 1 / 1 / 1; kiln x 1 / 1; prototype 1
- clang: `v=global i32 0 [1 dynamic init]`
- kiln: `v=global i32 1 [0 dynamic init]`
- fact: v constant -> dynamic
### n02_program2
```
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return 1; } };
extern int late; int look() { return late; }
int early = look();
int late = flag(Tag{});
int z = sizeof(Inj<int>);
int main() { return early == 0 ? 7 : 50; }
```
- exit: 7 / 7 / 7; kiln x 50 / 50; prototype 7
- clang: `late=global i32 0; early=global i32 0; z=global i32 1 [2 dynamic init]`
- kiln: `late=global i32 1; early=global i32 0; z=global i32 1 [1 dynamic init]`
- fact: early dynamic, late constant -> dynamic, z constant
### n03_ns_plain
```
constexpr int f(int);
int v = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `v=global i32 0 [1 dynamic init]`
- kiln: `v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### n04_ns_static
```
constexpr int f(int);
static int v = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZL1v=global i32 0 [1 dynamic init]`
- kiln: `_ZL1v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### n05_ns_inline
```
constexpr int f(int);
inline int v = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `v=global i32 0; llvm.used=appending global [1 x ptr] [ptr @v] [1 dynamic init guard1]`
- kiln: `v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### n06_ns_const
```
constexpr int f(int);
const int v = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return *&v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 55; prototype 55
- clang: `_ZL1v=global i32 0 [1 dynamic init]`
- kiln: `_ZL1v=constant i32 30 [0 dynamic init]`
- kiln, facts on: `_ZL1v=constant i32 55 [0 dynamic init]`
- fact: v early-static -> dynamic
### n07_ns_extern_const
```
constexpr int f(int);
extern const int v = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return *&v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 55; prototype 55
- clang: `v=global i32 0 [1 dynamic init]`
- kiln: `v=constant i32 30 [0 dynamic init]`
- kiln, facts on: `v=constant i32 55 [0 dynamic init]`
- fact: v early-static -> dynamic
### n08_ns_thread_local
```
constexpr int f(int);
thread_local int v = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `v=global i32 0; _ZTH1v=alias void (), ptr @__tls_init [1 dynamic init]`
- kiln: `v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### n09_ns_static_thread_local
```
constexpr int f(int);
static thread_local int v = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZL1v=global i32 0; _ZTHL1v=alias void (), ptr @__tls_init [1 dynamic init]`
- kiln: `_ZL1v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### n10_ns_ref
```
constexpr int f(int);
const int& v = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `v=global ptr null; _ZGR1v_=global i32 0 [1 dynamic init]`
- kiln: `_ZGR1v_=global i32 30; v=constant ptr @_ZGR1v_ [0 dynamic init]`
- fact: v constant -> dynamic
### n11_ns_double
```
constexpr double f(int);
const double v = f(0);
constexpr double f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return (int)*&v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZL1v=global double 0.000000e+00 [1 dynamic init]`
- kiln: `_ZL1v=constant double 3.000000e+01 [0 dynamic init]`
- fact: v constant -> dynamic
### n12_ns_agg_list
```
constexpr int f(int);
struct A{int a,b;}; A v = {f(0), 0};
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v.a; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `v=global %struct.A zeroinitializer [1 dynamic init]`
- kiln: `v=global %struct.A { i32 30, i32 0 } [0 dynamic init]`
- fact: v constant -> dynamic
### n13_ns_static_agg_list
```
constexpr int f(int);
struct A{int a,b;}; static A v = {f(0), 0};
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v.a; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZL1v=global %struct.A zeroinitializer [1 dynamic init]`
- kiln: `_ZL1v=global %struct.A { i32 30, i32 0 } [0 dynamic init]`
- fact: v constant -> dynamic
### n14_ns_ctor
```
struct A{int a; constexpr A(int);}; 
A v(0);
constexpr A::A(int):a(__builtin_is_constant_evaluated()?30:55){}
int main() { return v.a; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `v=global %struct.A zeroinitializer [1 dynamic init]`
- kiln: `v=global %struct.A { i32 30 } [0 dynamic init]`
- fact: v constant -> dynamic
### n15_ns_static_ctor
```
struct A{int a; constexpr A(int);}; 
static A v(0);
constexpr A::A(int):a(__builtin_is_constant_evaluated()?30:55){}
int main() { return v.a; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZL1v=global %struct.A zeroinitializer [1 dynamic init]`
- kiln: `_ZL1v=global %struct.A { i32 30 } [0 dynamic init]`
- fact: v constant -> dynamic
### n16_anon_ns
```
constexpr int f(int);
namespace { int v = f(0); }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZN12_GLOBAL__N_11vE=global i32 0 [1 dynamic init]`
- kiln: `_ZN12_GLOBAL__N_11vE=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### n17_ns_static_unused
```
constexpr int f(int);
static int v = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return 3; }
```
- exit: 3 / 3 / 3; kiln x 3 / 3; prototype 3
- clang: `_ZL1v=global i32 0 [1 dynamic init]`
- kiln: `[0 dynamic init]`
- fact: v constant -> dynamic
### n18_static_member_out
```
constexpr int f(int);
struct S{ static int m; }; int S::m = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return S::m; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZN1S1mE=global i32 0 [1 dynamic init]`
- kiln: `_ZN1S1mE=global i32 30 [0 dynamic init]`
- fact: m constant -> dynamic
### n19_static_member_inline
```
constexpr int f(int);
struct S{ inline static int m = f(0); };
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return S::m; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZN1S1mE=global i32 0; llvm.used=appending global [1 x ptr] [ptr @_ZN1S1mE] [1 dynamic init guard1]`
- kiln: `_ZN1S1mE=global i32 30 [0 dynamic init]`
- fact: m constant -> dynamic
### n20_static_member_constinclass
```
struct S{ static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } inline static int m = f(0); };
int main() { return S::m; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZN1S1mE=global i32 0; llvm.used=appending global [1 x ptr] [ptr @_ZN1S1mE] [1 dynamic init guard1]`
- kiln: `_ZN1S1mE=global i32 30 [0 dynamic init]`
- fact: m constant -> dynamic
### q01_read_before_init
```
constexpr int f(int);
extern const int w;
int early = w;
const int w = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return early; }
```
- exit: 0 / 0 / 0; kiln x 55 / 55; prototype 0
- clang: `early=global i32 0; w=global i32 0 [2 dynamic init]`
- kiln: `early=global i32 55; w=constant i32 30 [0 dynamic init]`
- kiln, facts on: `early=global i32 55; w=constant i32 55 [0 dynamic init]`
- fact: early early-static -> dynamic, w early-static -> dynamic
### q02_read_in_function
```
constexpr int f(int);
int rd();
int early = rd();
extern const int w;
const int w = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int rd() { return w; }
int main() { return early; }
```
- exit: 0 / 0 / 0; kiln x 55 / 55; prototype 0
- clang: `early=global i32 0; w=global i32 0 [2 dynamic init]`
- kiln: `early=global i32 0; w=constant i32 30 [1 dynamic init]`
- kiln, facts on: `early=global i32 0; w=constant i32 55 [1 dynamic init]`
- fact: early dynamic, w early-static -> dynamic
### q03_read_plain
```
constexpr int f(int);
int rd();
int early = rd();
int w = f(0);
constexpr int f(int){ return 30; }
int rd() { return w; }
int main() { return early; }
```
- exit: 0 / 0 / 0; kiln x 30 / 30; prototype 0
- clang: `early=global i32 0; w=global i32 0 [2 dynamic init]`
- kiln: `early=global i32 0; w=global i32 30 [1 dynamic init]`
- fact: early dynamic, w constant -> dynamic
### r01_late_extern_const
```
extern const int a;
int v = a;
const int a = 9;
int main() { return v; }
```
- exit: 9 / 9 / 9; kiln x 9 / 9; prototype 9
- clang: `v=global i32 0; a=constant i32 9 [1 dynamic init]`
- kiln: `v=global i32 9; a=constant i32 9 [0 dynamic init]`
- fact: v constant -> dynamic, a constant
### r02_late_static_member
```
struct S{ static const int a; };
int v = S::a;
const int S::a = 9;
int main() { return v; }
```
- exit: 9 / 9 / 9; kiln x 9 / 9; prototype 9
- clang: `v=global i32 0; _ZN1S1aE=constant i32 9 [1 dynamic init]`
- kiln: `v=global i32 9; _ZN1S1aE=constant i32 9 [0 dynamic init]`
- fact: v constant -> dynamic, a constant
### r03_late_inline_constexpr_member
```
struct S{ static const int a; };
int v = S::a;
constexpr int S::a = 9;
int main() { return v; }
```
- exit: 9 / 9 / 9; kiln x 9 / 9; prototype 9
- clang: `v=global i32 0; _ZN1S1aE=constant i32 9 [1 dynamic init]`
- kiln: `v=global i32 9; _ZN1S1aE=constant i32 9 [0 dynamic init]`
- fact: v constant -> dynamic, a constant
### r04_late_var_template_spec
```
template<class T> extern const int vt;
int v = vt<int>;
template<> const int vt<int> = 9;
int main() { return v; }
```
- exit: reject / reject / reject; kiln reject / reject; prototype reject
- clang: `ERR`
- kiln: `ERR`
- fact: v dynamic
### r05_late_var_template_def
```
template<class T> extern const int vt;
int v = vt<int>;
template<class T> const int vt = 9;
int main() { return v; }
```
- exit: reject / reject / 9; kiln x 9 / 9; prototype 9
- clang: `v=global i32 0; _Z2vtIiE=constant i32 [1 dynamic init]`
- kiln: `v=global i32 9 [0 dynamic init]`
- fact: v constant -> dynamic, vt constant
### r06_late_member_template_def
```
template<class T> struct S{ static const int a; };
int v = S<int>::a;
template<class T> const int S<T>::a = 9;
int main() { return v; }
```
- exit: reject / reject / 9; kiln x 9 / 9; prototype 9
- clang: `v=global i32 0; _ZN1SIiE1aE=constant i32 [1 dynamic init]`
- kiln: `v=global i32 9 [0 dynamic init]`
- fact: v constant -> dynamic, a constant
### r07_late_member_expl_spec
```
template<class T> struct S{ static const int a; };
template<> const int S<int>::a;
int v = S<int>::a;
template<> const int S<int>::a = 9;
int main() { return v; }
```
- exit: 9 / 9 / 9; kiln x 9 / 9; prototype 9
- clang: `v=global i32 0; _ZN1SIiE1aE=constant i32 9 [1 dynamic init]`
- kiln: `v=global i32 9; _ZN1SIiE1aE=constant i32 9 [0 dynamic init]`
- fact: v constant -> dynamic, a constant
### r08_late_function_template_def
```
template<class T> constexpr int ft(T);
int v = ft(0);
template<class T> constexpr int ft(T){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `v=global i32 0 [1 dynamic init]`
- kiln: `v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### r09_late_function_template_spec
```
template<class T> constexpr int ft(T);
template<> constexpr int ft(int);
int v = ft(0);
template<> constexpr int ft(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `v=global i32 0 [1 dynamic init]`
- kiln: `v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### r10_late_member_function_template_class
```
template<class T> struct S{ constexpr int g() const; };
int v = S<int>{}.g();
template<class T> constexpr int S<T>::g() const { return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `v=global i32 0 [1 dynamic init]`
- kiln: `v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### r11_class_completed_later_addr
```
struct A; struct B; extern A a; extern B b;
bool v = (void*)&a != (void*)&b;
struct A { int x; }; struct B { int y; }; A a; B b;
int main() { return v; }
```
- exit: 1 / 1 / 1; kiln 1 / 1; prototype 1
- clang: `v=global i8 1; a=global %struct.A zeroinitializer; b=global %struct.B zeroinitializer [0 dynamic init]`
- kiln: `v=global i8 1; a=global %struct.A zeroinitializer; b=global %struct.B zeroinitializer [0 dynamic init]`
- fact: v constant, a constant, b constant
### r12_class_completed_later_dyncast
```
struct B; struct A; extern A& ra;
struct A { int x=4; constexpr int get() const; }; extern const A a;
int v = a.get();
constexpr int A::get() const { return x; }
constexpr A a{};
int main() { return v; }
```
- exit: 4 / 4 / 4; kiln x 4 / 4; prototype 4
- clang: `v=global i32 0; a=constant %struct.A { i32 4 } [1 dynamic init]`
- kiln: `v=global i32 4; a=constant %struct.A { i32 4 } [0 dynamic init]`
- fact: v constant -> dynamic, a constant
### r13_weak_later
```
extern int w;
bool v = &w != nullptr;
extern int w __attribute__((weak));
int main() { return v; }
```
- exit: 1 / 1 / reject; kiln x 0 / 0; prototype 1
- clang: `v=global i8 1 [0 dynamic init]`
- kiln: `v=global i8 0; w=extern_weak global i32 [1 dynamic init]`
- fact: v dynamic -> constant
### r14_array_completed_later
```
extern int arr[];
int* v = &arr[3];
bool b = (&arr[3] == &arr[2]+1);
int arr[5];
int main() { return b && v == arr+3; }
```
- exit: 1 / 1 / 1; kiln x 1 / 1; prototype 1
- clang: `v=global ptr getelementptr (i8, ptr @arr, i64 12); b=global i8 1; arr=global [5 x i32] zeroinitializer [0 dynamic init]`
- kiln: `v=global ptr null; b=global i8 0; arr=global [5 x i32] zeroinitializer [2 dynamic init]`
- fact: v dynamic, b dynamic, arr constant
### r15_late_extern_const_static
```
extern const int a;
static int v = a;
const int a = 9;
int main() { return v; }
```
- exit: 9 / 9 / 9; kiln 9 / 9; prototype 9
- clang: `a=constant i32 9; _ZL1v=global i32 9 [0 dynamic init]`
- kiln: `a=constant i32 9; _ZL1v=global i32 9 [0 dynamic init]`
- fact: v constant -> early-static, a constant
### r16_nested_call_late
```
constexpr int f(int);
constexpr int g(int x){ return f(x); }
int v = g(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `v=global i32 0 [1 dynamic init]`
- kiln: `v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### r17_late_class_templ_instantiated
```
template<class T> struct W; 
constexpr int sz(const W<int>* p);
int v = sz(nullptr);
template<class T> struct W { int a[3]; };
constexpr int sz(const W<int>*){ return sizeof(W<int>); }
int main() { return v; }
```
- exit: 12 / 12 / 12; kiln x 12 / 12; prototype 12
- clang: `v=global i32 0 [1 dynamic init]`
- kiln: `v=global i32 12 [0 dynamic init]`
- fact: v constant -> dynamic
### r18_virtual_dtor_late
```
struct A{ int x; constexpr A():x(1){} constexpr ~A(); };
A v;
constexpr A::~A(){}
int main() { return v.x; }
```
- exit: 1 / 1 / 1; kiln x 1 / 1; prototype 1
- clang: `v=global %struct.A { i32 1 } [1 dynamic init]`
- kiln: `v=global %struct.A { i32 1 } [0 dynamic init]`
- fact: v constant
### r19_const_virtual_dtor_late
```
struct A{ int x; constexpr A():x(1){} constexpr ~A(); };
const A v;
constexpr A::~A(){}
int main() { return v.x; }
```
- exit: 1 / 1 / 1; kiln x 1 / 1; prototype 1
- clang: `_ZL1v=global %struct.A { i32 1 } [1 dynamic init]`
- kiln: `_ZL1v=constant %struct.A { i32 1 } [0 dynamic init]`
- fact: v constant
### t01_vt_implicit
```
constexpr int f(int);
template<class T> int m = f(T());
int x = m<int>;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return m<int>; }
```
- exit: 30 / 30 / 55; kiln 30 / 30; prototype 30
- clang: `x=global i32 0; _Z1mIiE=global i32 30 [1 dynamic init]`
- kiln: `x=global i32 0; _Z1mIiE=global i32 30 [1 dynamic init]`
- fact: x dynamic, m constant
### t02_vt_const
```
constexpr int f(int);
template<class T> const int m = f(T());
int x = m<int>;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return *&m<int>; }
```
- exit: 55 / 55 / 55; kiln x 30 / 55; prototype 55
- clang: `_Z1mIiE=global i32 0; x=global i32 0; llvm.used=appending global [1 x ptr] [ptr @_Z1mIiE] [2 dynamic init guard1]`
- kiln: `x=global i32 55; _Z1mIiE=constant i32 30 [0 dynamic init]`
- kiln, facts on: `x=global i32 55; _Z1mIiE=constant i32 55 [0 dynamic init]`
- fact: x dynamic, m early-static -> dynamic
### t03_member
```
constexpr int f(int);
template<class T> struct X{ static int m; }; template<class T> int X<T>::m=f(T());
int x = X<int>::m;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return X<int>::m; }
```
- exit: 30 / 30 / 55; kiln 30 / 30; prototype 30
- clang: `x=global i32 0; _ZN1XIiE1mE=global i32 30 [1 dynamic init]`
- kiln: `x=global i32 0; _ZN1XIiE1mE=global i32 30 [1 dynamic init]`
- fact: x dynamic, m constant
### t04_member_const
```
constexpr int f(int);
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=f(T());
int x = X<int>::m;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return *&X<int>::m; }
```
- exit: 55 / 55 / 55; kiln x 30 / 55; prototype 55
- clang: `_ZN1XIiE1mE=global i32 0; x=global i32 0; llvm.used=appending global [1 x ptr] [ptr @_ZN1XIiE1mE] [2 dynamic init guard1]`
- kiln: `x=global i32 55; _ZN1XIiE1mE=constant i32 30 [0 dynamic init]`
- kiln, facts on: `x=global i32 55; _ZN1XIiE1mE=constant i32 55 [0 dynamic init]`
- fact: x dynamic, m early-static -> dynamic
### t05_member_inline
```
constexpr int f(int);
template<class T> struct X{ inline static int m=f(T()); };
int x = X<int>::m;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return X<int>::m; }
```
- exit: 30 / 30 / 55; kiln 30 / 30; prototype 30
- clang: `x=global i32 0; _ZN1XIiE1mE=global i32 30 [1 dynamic init]`
- kiln: `x=global i32 0; _ZN1XIiE1mE=global i32 30 [1 dynamic init]`
- fact: x dynamic, m constant
### t06_member_explicit_inst
```
constexpr int f(int);
template<class T> struct X{ static int m; }; template<class T> int X<T>::m=f(T());
template struct X<int>;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return X<int>::m; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZN1XIiE1mE=global i32 0; llvm.used=appending global [1 x ptr] [ptr @_ZN1XIiE1mE] [1 dynamic init guard1]`
- kiln: `_ZN1XIiE1mE=global i32 30 [0 dynamic init]`
- fact: m constant -> dynamic
### t07_vt_explicit_inst
```
constexpr int f(int);
template<class T> int m = f(T());
template int m<int>;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return m<int>; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_Z1mIiE=global i32 0; llvm.used=appending global [1 x ptr] [ptr @_Z1mIiE] [1 dynamic init guard1]`
- kiln: `_Z1mIiE=global i32 30 [0 dynamic init]`
- fact: m constant -> dynamic
### t08_member_expl_spec
```
constexpr int f(int);
template<class T> struct X{ static int m; }; template<> int X<int>::m=f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return X<int>::m; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZN1XIiE1mE=global i32 0 [1 dynamic init]`
- kiln: `_ZN1XIiE1mE=global i32 30 [0 dynamic init]`
- fact: m constant -> dynamic
### t09_member_late_use_control
```
constexpr int f(int);
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=f(T());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return *&X<int>::m; }
```
- exit: 30 / 30 / 30; kiln 30 / 30; prototype 30
- clang: `_ZN1XIiE1mE=constant i32 30 [0 dynamic init]`
- kiln: `_ZN1XIiE1mE=constant i32 30 [0 dynamic init]`
- fact: m constant
### o_ac
```
constexpr int f(int); int g(){ const int v=f(0); return +v; } constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 30
- clang: `[0 dynamic init]`
- kiln: `[0 dynamic init]`
### o_s
```
constexpr int f(int); int g(){ static int v=f(0); return v; } constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZZ1gvE1v=global i32 0 [0 dynamic init guard1]`
- kiln: `_ZZ1gvE1v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### o_sc
```
constexpr int f(int); int g(){ static const int v=f(0); return v; } constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 55 / 55; prototype 55
- clang: `_ZZ1gvE1v=global i32 0 [0 dynamic init guard1]`
- kiln: `_ZZ1gvE1v=constant i32 30 [0 dynamic init]`
- kiln, facts on: `_ZZ1gvE1v=constant i32 55 [0 dynamic init]`
- fact: v early-static -> dynamic
### o_tl
```
constexpr int f(int); int g(){ thread_local int v=f(0); return v; } constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZZ1gvE1v=global i32 0 [0 dynamic init guard1]`
- kiln: `_ZZ1gvE1v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### t_ac
```
constexpr int f(int); template<class T> auto sl(){ const int v=f(T()); return +v; } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 30
- clang: `x=global i32 4 [0 dynamic init]`
- kiln: `x=global i32 4 [0 dynamic init]`
- fact: x constant
### t_lac
```
constexpr int f(int); template<class T> auto sl(){ auto l=[]{ const int v=f(T()); return +v; }; return l(); } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 30
- clang: `x=global i32 4; __const._Z2slIiEDav.l=private constant %class.anon undef [0 dynamic init]`
- kiln: `x=global i32 4; __const._Z2slIiEDav.l=private constant %class.anon undef [0 dynamic init]`
- fact: x constant
### t_lam
```
constexpr int f(int); template<class T> auto sl(){ auto l=[]{ static int v=f(T()); return v; }; return l(); } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `x=global i32 4; __const._Z2slIiEDav.l=private constant %class.anon undef; _ZZZ2slIiEDavENKUlvE_clEvE1v=global i32 55 [0 dynamic init]`
- kiln: `x=global i32 4; __const._Z2slIiEDav.l=private constant %class.anon undef; _ZZZ2slIiEDavENKUlvE_clEvE1v=global i32 30 [0 dynamic init]`
- fact: x constant, v constant -> early-static
### t_late
```
constexpr int f(int); template<class T> auto sl(){ static int v=f(T()); return v; } constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
```
- exit: 30 / 30 / 30; kiln 30 / 30; prototype 30
- clang: `_ZZ2slIiEDavE1v=global i32 30 [0 dynamic init]`
- kiln: `_ZZ2slIiEDavE1v=global i32 30 [0 dynamic init]`
- fact: v constant
### t_ref
```
constexpr int f(int); template<class T> auto sl(){ const int& v=f(T()); return +v; } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln 55 / 55; prototype 55
- clang: `x=global i32 4 [0 dynamic init]`
- kiln: `x=global i32 4 [0 dynamic init]`
- fact: x constant
### t_s
```
constexpr int f(int); template<class T> auto sl(){ static int v=f(T()); return v; } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 55 [0 dynamic init]`
- kiln: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 30 [0 dynamic init]`
- fact: x constant, v constant -> early-static
### t_sc
```
constexpr int f(int); template<class T> auto sl(){ static const int v=f(T()); return v; } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln x 55 / 55; prototype 55
- clang: `x=global i32 4; _ZZ2slIiEDavE1v=constant i32 55 [0 dynamic init]`
- kiln: `x=global i32 4; _ZZ2slIiEDavE1v=constant i32 30 [0 dynamic init]`
- kiln, facts on: `x=global i32 4; _ZZ2slIiEDavE1v=constant i32 55 [0 dynamic init]`
- fact: x constant, v early-static
### t_tl
```
constexpr int f(int); template<class T> auto sl(){ thread_local int v=f(T()); return v; } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 55 [0 dynamic init]`
- kiln: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 30 [0 dynamic init]`
- fact: x constant, v constant -> early-static

