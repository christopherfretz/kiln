// [class.access]/5, [class.protected]/1: an element of an aggregate is made by
// a constructor call of its own, whose access error names the member, however
// deep the element is and also when a member or a base is initialized from the
// list. A conversion or an array element on the way is not the member
// (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ diag: 30:32 error "field of type 'W' has private constructor"
//@ diag: 31:35 error "field of type 'W' has private constructor"
//@ diag: 32:31 error "field of type 'W' has private constructor"
//@ diag: 33:36 error "field of type 'W' has private constructor"
//@ diag: 34:35 error "field of type 'W' has private constructor"
//@ diag: 35:40 error "field of type 'W' has private constructor"
//@ diag: 36:45 error "field of type 'W' has private constructor"
//@ diag: 37:51 error "field of type 'W' has private constructor"
//@ diag: 38:41 error "field of type 'W' has private constructor"
//@ diag: 39:35 error "calling a private constructor of class 'W'"
//@ diag: 40:42 error "field of type 'W' has private constructor"
//@ diag: 41:6 error "field of type 'W' has private constructor"
//@ diag: 42:9 error "field of type 'W' has private constructor"
//@ diag: 43:10 error "field of type 'W' has private constructor"
//@ diag: 44:25 error "field of type 'W' has private constructor"
//@ diag: 45:17 error "field of type 'W' has private constructor"
class W { W(int); public: W(); };
struct H { W w; };
struct I { int i; W w; };
struct N { int i; H h; };
struct A { int i; H h[2]; };
struct R { W w[1]; };
struct M1 { H h; M1(int i) : h{i} {} };
struct M2 { I h; M2(int i) : h{1, i} {} };
struct M3 : H { M3(int i) : H{i} {} };
struct M4 { N n; M4(int i) : n{1, {i}} {} };
struct M5 { N n; M5(int i) : n{1, i} {} };
struct M6 { H h[2]; M6(int i) : h{{}, {i}} {} };
struct M7 { I h; M7(int i) : h{.i = 1, .w = i} {} };
struct M8 { N n; M8(int i) : n{.i = 1, .h = {.w = i}} {} };
struct M9 { A a; M9(int i) : a{1, {{}, {i}}} {} };
struct M10 { R r; M10(int i) : r{{i}} {} };
struct M11 { I h; M11(int i) : h{.i = 1, .w{i}} {} };
H v1{1};
I v2{1, 1};
N v3{1, {1}};
N v4{.i = 1, .h = {.w = 1}};
H v5[2] = {{}, {1}};
