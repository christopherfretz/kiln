// [expr.const]/13-14, [temp.arg.nontype] (C++23 pre-P4101R1): a non-type
// template argument's constant-expression result may not be a pointer,
// reference, or member pointer to an immediate function (plain `consteval` or
// escalated `constexpr` template specialization), nor a structural class,
// array, or base subobject containing one.
//@ expect: compile-fail
//@ std: c++23
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 87:8 error "non-type template argument is not a constant expression"
//@ diag: 87:8 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 75:33 note "declared here"
//@ diag: 88:8 error "non-type template argument is not a constant expression"
//@ diag: 88:8 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 75:33 note "declared here"
//@ diag: 89:9 error "non-type template argument is not a constant expression"
//@ diag: 89:9 note "reference to a consteval declaration is not a constant expression"
//@ diag: 75:33 note "declared here"
//@ diag: 90:8 error "non-type template argument is not a constant expression"
//@ diag: 90:8 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 73:15 note "declared here"
//@ diag: 91:8 error "non-type template argument is not a constant expression"
//@ diag: 91:8 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 73:15 note "declared here"
//@ diag: 92:9 error "non-type template argument is not a constant expression"
//@ diag: 92:9 note "reference to a consteval declaration is not a constant expression"
//@ diag: 73:15 note "declared here"
//@ diag: 93:4 error "non-type template argument is not a constant expression"
//@ diag: 93:4 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 77:17 note "declared here"
//@ diag: 94:4 error "non-type template argument is not a constant expression"
//@ diag: 94:4 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 78:35 note "declared here"
//@ diag: 95:7 error "non-type template argument is not a constant expression"
//@ diag: 95:7 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 80:45 note "declared here"
//@ diag: 100:6 error "non-type template argument is not a constant expression"
//@ diag: 100:6 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 98:17 note "declared here"
//@ diag: 114:4 error "non-type template argument is not a constant expression"
//@ diag: 114:4 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 75:33 note "declared here"
//@ diag: 115:4 error "non-type template argument is not a constant expression"
//@ diag: 115:4 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 73:15 note "declared here"
//@ diag: 116:5 error "non-type template argument is not a constant expression"
//@ diag: 116:5 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 77:17 note "declared here"
//@ diag: 117:5 error "non-type template argument is not a constant expression"
//@ diag: 117:5 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 78:35 note "declared here"
//@ diag: 118:5 error "non-type template argument is not a constant expression"
//@ diag: 118:5 note "reference to a consteval declaration is not a constant expression"
//@ diag: 73:15 note "declared here"
//@ diag: 119:4 error "non-type template argument is not a constant expression"
//@ diag: 119:4 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 77:17 note "declared here"
//@ diag: 120:4 error "non-type template argument is not a constant expression"
//@ diag: 120:4 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 77:17 note "declared here"
//@ diag: 124:12 error "non-type template argument is not a constant expression"
//@ diag: 124:12 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 75:33 note "declared here"
//@ diag: 125:3 error "non-type template argument is not a constant expression"
//@ diag: 125:3 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 75:33 note "declared here"
//@ diag: 128:10 error "non-type template argument is not a constant expression"
//@ diag: 128:10 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 73:15 note "declared here"
//@ diag: 129:10 error "non-type template argument is not a constant expression"
//@ diag: 129:10 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 75:33 note "declared here"
consteval int sq(int x) { return x * x; }
int g;
template<class T> constexpr int a(T) { return sq(g); }
struct S {
  consteval int cm(int x) { return x; }
  template<class T> constexpr int m(T) { return sq(g); }
};
template<class T> struct SC { constexpr int m(T x) { return sq(x); } };

template<class T, int(*)(int)> struct Y {};
template<class T, int(&)(int)> struct Yr {};
template<int(S::*)(int)> struct Ym {};
template<int(SC<int>::*)(int)> struct YmCls {};

Y<int, &a<int>> y1;
Y<int, a<int>> y2;
Yr<int, a<int>> y3;
Y<int, &sq> y4;
Y<int, sq> y5;
Yr<int, sq> y6;
Ym<&S::cm> y7;
Ym<&S::m<int>> y8;
YmCls<&SC<int>::m> y9;

struct Def {
  consteval int cm(int x) { return x; }
  template<int(Def::*)(int)> struct YD {};
  YD<&Def::cm> yd;
};

struct W { int(*p)(int); };
struct Wm { int(S::*p)(int); };
struct Wr { int(&r)(int); };
struct Der : Wm {};
struct Arr { int(S::*a[2])(int); };
template<W> struct CW {};
template<Wm> struct CWm {};
template<Wr> struct CWr {};
template<Der> struct CD {};
template<Arr> struct CA {};

CW<W{&a<int>}> cw1;
CW<W{&sq}> cw2;
CWm<Wm{&S::cm}> cw3;
CWm<Wm{&S::m<int>}> cw4;
CWr<Wr{sq}> cw5;
CD<Der{{&S::cm}}> cd;
CA<Arr{{nullptr, &S::cm}}> ca;

template<int(*)(int)> int v = 1;
template<int(*)(int)> using A = int;
int vx = v<&a<int>>;
A<&a<int>> ax;

consteval int in_imm() {
  Y<int, &sq> y1;
  Y<int, &a<int>> y2;
  (void)y1;
  (void)y2;
  return 0;
}
