// [dcl.attr.deprecated]/4, [temp.param], [temp.alias] (WP-4854):
// deprecated-context suppression covers template-heads of deprecated member
// function/variable templates and template-heads and type-ids of alias
// templates at namespace and class scope, while non-deprecated controls and
// sibling declarations still warn.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ diag: 91:19 warning "'DC<int>' is deprecated"
//@ diag: 95:3 note "in instantiation of template type alias 'Dep' requested here"
//@ diag: 63:28 note "'DC<int>' has been explicitly marked deprecated here"
//@ diag: 128:3 warning "'Old' is deprecated"
//@ diag: 61:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 140:22 warning "'Old' is deprecated"
//@ diag: 61:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 141:22 warning "'D' is deprecated"
//@ diag: 62:29 note "'D' has been explicitly marked deprecated here"
//@ diag: 142:22 warning "'Old' is deprecated"
//@ diag: 61:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 148:20 warning "'Old' is deprecated"
//@ diag: 61:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 149:20 warning "'D' is deprecated"
//@ diag: 62:29 note "'D' has been explicitly marked deprecated here"
//@ diag: 150:10 warning "'Old' is deprecated"
//@ diag: 61:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 151:36 warning "'Old' is deprecated"
//@ diag: 61:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 152:47 warning "'Old' is deprecated"
//@ diag: 61:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 153:20 warning "'Old' is deprecated"
//@ diag: 61:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 154:20 warning "'Old' is deprecated"
//@ diag: 61:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 155:20 warning "'Old' is deprecated"
//@ diag: 61:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 156:28 warning "'Old' is deprecated"
//@ diag: 61:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 157:13 warning "'Old' is deprecated"
//@ diag: 61:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 161:22 warning "'Old' is deprecated"
//@ diag: 61:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 162:22 warning "'D' is deprecated"
//@ diag: 62:29 note "'D' has been explicitly marked deprecated here"
//@ diag: 163:12 warning "'Old' is deprecated"
//@ diag: 61:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 164:38 warning "'Old' is deprecated"
//@ diag: 61:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 165:50 warning "'Old' is deprecated"
//@ diag: 61:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 166:22 warning "'Old' is deprecated"
//@ diag: 61:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 167:22 warning "'Old' is deprecated"
//@ diag: 61:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 168:22 warning "'Old' is deprecated"
//@ diag: 61:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 169:31 warning "'Old' is deprecated"
//@ diag: 61:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 170:16 warning "'Old' is deprecated"
//@ diag: 61:10 note "'Old' has been explicitly marked deprecated here"

struct [[deprecated]] Old {};
template<class T> using D [[deprecated]] = T;
template<class T> struct [[deprecated]] DC {};
template<class T> struct [[deprecated]] OldTpl {};

namespace ns_depr {
template<class T = Old> [[deprecated]] void f1();
template<class T = D<int>> [[deprecated]] void f2();
template<class T = DC<int>> [[deprecated]] void f3();
template<Old *P = nullptr> [[deprecated]] void f4();
template<template<class> class TT = OldTpl> [[deprecated]] void f5();
template<class T> requires (sizeof(Old) > 0) [[deprecated]] void f6();
template<class T> [[deprecated]] void f7() requires (sizeof(Old) > 0);
template<class T = Old> void f8() __attribute__((deprecated));
template<class T = Old> [[deprecated]] Old f9(Old) { Old y; return y; }

template<class T> struct [[deprecated]] C1 : Old { Old m; };

template<class T> using A1 [[deprecated]] = Old;
template<class T> using A2 [[deprecated]] = D<int>;
template<class T> using A3 [[deprecated]] = DC<int>;
template<class T = Old> using A4 [[deprecated]] = T;
template<class T = D<int>> using A5 [[deprecated]] = T;
template<class T = Old> using A6 [[deprecated]] = Old;
template<class T> using A7 __attribute__((deprecated)) = Old;

// Non-deprecated alias templates: clang aborts delayed diagnostics on alias
// templates, while dependent RHS names still diagnose on instantiation.
template<class T> using B1 = Old;
template<class T = Old> using B2 = T;
template<class T> using Dep = DC<T>;
void use_non_depr_aliases() {
  B1<int> b1;
  B2<> b2;
  Dep<int> dep;
  (void)b1; (void)b2; (void)dep;
}
}

struct MemberDepr {
  template<class T = Old> [[deprecated]] void mf1();
  template<class T = D<int>> [[deprecated]] void mf2();
  template<class T = DC<int>> [[deprecated]] void mf3();
  template<Old *P = nullptr> [[deprecated]] void mf4();
  template<template<class> class TT = OldTpl> [[deprecated]] void mf5();
  template<class T> requires (sizeof(Old) > 0) [[deprecated]] void mf6();
  template<class T> [[deprecated]] void mf7() requires (sizeof(Old) > 0);
  template<class T = Old> void mf8() __attribute__((deprecated));
  template<class T = Old> [[deprecated]] Old mf9(Old) { Old y; return y; }
  template<class T = Old> [[deprecated]] friend void mff() {}

  template<class T = Old> [[deprecated]] static int mv1;
  template<class T = D<int>> [[deprecated]] static int mv2;
  template<class T = Old> [[deprecated]] static constexpr int mv3 = sizeof(Old);

  template<class T> using MA1 [[deprecated]] = Old;
  template<class T> using MA2 [[deprecated]] = D<int>;
  template<class T> using MA3 [[deprecated]] = DC<int>;
  template<class T = Old> using MA4 [[deprecated]] = T;
  template<class T = D<int>> using MA5 [[deprecated]] = T;
  template<class T = Old> using MA6 [[deprecated]] = Old;
  template<class T> using MA7 __attribute__((deprecated)) = Old;

  template<class T> using MB1 = Old;
  template<class T = Old> using MB2 = T;

  // Sibling declarations after deprecated member templates must still warn.
  Old sibling_after_templates;
};

template<class U>
struct Outer {
  template<class T = Old> [[deprecated]] void mf1();
  template<class T = D<int>> [[deprecated]] void mf2();
  template<class T = Old> using MA1 [[deprecated]] = Old;
  template<class T = D<int>> using MA2 [[deprecated]] = D<int>;
  template<class T = Old> [[deprecated]] static int mv1;

  // Non-deprecated controls inside a class template.
  template<class T = Old> void mf_ctrl();
  template<class T = D<int>> void mf_ctrl2();
  template<class T = Old> static int mv_ctrl;
};
Outer<int> outer_inst;

// Non-deprecated controls at namespace and class scope.
namespace ns_ctrl {
template<class T = Old> void cf1();
template<class T = D<int>> void cf2();
template<Old *P = nullptr> void cf3();
template<class T> requires (sizeof(Old) > 0) void cf4();
template<class T> void cf5() requires (sizeof(Old) > 0);
template<class T = Old> struct CC1 {};
template<class T = Old> struct CCF;
template<class T = Old> int cv1 = 0;
using NA1 [[deprecated]] = Old;
using NA2 = Old;
}

struct MemberCtrl {
  template<class T = Old> void cmf1();
  template<class T = D<int>> void cmf2();
  template<Old *P = nullptr> void cmf3();
  template<class T> requires (sizeof(Old) > 0) void cmf4();
  template<class T> void cmf5() requires (sizeof(Old) > 0);
  template<class T = Old> struct CMC1 {};
  template<class T = Old> struct CMCF;
  template<class T = Old> static int cmv1;
  using NMA1 [[deprecated]] = Old;
  using NMA2 = Old;
};
