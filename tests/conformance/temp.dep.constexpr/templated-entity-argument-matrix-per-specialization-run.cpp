// Route matrix for template arguments that designate a templated entity
// ([temp.dep.temp]/3, [temp.dep.constexpr]/5): every way such an argument
// reaches a template-id (rows; one namespace each, named in `main`) for a
// class, alias, variable and function template with a reference, pointer,
// `auto`, `decltype(auto)` and pack parameter. Each `sink` is one object
// per specialization, so two instantiations of the enclosing template
// name different specializations exactly when their results differ.
// These rows are one specialization per instantiation in kiln and one
// for all in clang 19 and 22: an explicit argument of a function
// template, a subobject, pointer arithmetic, a class value holding a
// decayed array.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ args: -w
//@ oracle: none
//@ xfail(clang): one specialization for every instantiation of the enclosing template
//@ stdout: 0
#include <cstdio>
template <int &> struct R { static void *sink() { static char c; return &c; } };
template <int &v> using aR = R<v>;
template <int &> char sinkv_R = 0;
template <int &> void *sinkf_R() { static char c; return &c; }
template <const int &> struct RC { static void *sink() { static char c; return &c; } };
template <const int &v> using aRC = RC<v>;
template <const int &> char sinkv_RC = 0;
template <const int &> void *sinkf_RC() { static char c; return &c; }
template <int *> struct P { static void *sink() { static char c; return &c; } };
template <int *v> using aP = P<v>;
template <int *> char sinkv_P = 0;
template <int *> void *sinkf_P() { static char c; return &c; }
template <auto> struct AV { static void *sink() { static char c; return &c; } };
template <auto v> using aAV = AV<v>;
template <auto> char sinkv_AV = 0;
template <auto> void *sinkf_AV() { static char c; return &c; }
template <auto &> struct AVR { static void *sink() { static char c; return &c; } };
template <auto &v> using aAVR = AVR<v>;
template <auto &> char sinkv_AVR = 0;
template <auto &> void *sinkf_AVR() { static char c; return &c; }
template <decltype(auto)> struct DA { static void *sink() { static char c; return &c; } };
template <decltype(auto) v> using aDA = DA<v>;
template <decltype(auto)> char sinkv_DA = 0;
template <decltype(auto)> void *sinkf_DA() { static char c; return &c; }
template <int &...> struct RP { static void *sink() { static char c; return &c; } };
template <int &...v> using aRP = RP<v...>;
template <int &...> char sinkv_RP = 0;
template <int &...> void *sinkf_RP() { static char c; return &c; }
template <auto...> struct AVP { static void *sink() { static char c; return &c; } };
template <auto...v> using aAVP = AVP<v...>;
template <auto...> char sinkv_AVP = 0;
template <auto...> void *sinkf_AVP() { static char c; return &c; }
template <int> struct V { static void *sink() { static char c; return &c; } };

struct H {
template <int &> struct R { static void *sink() { static char c; return &c; } };
template <int &v> using aR = R<v>;
template <int &> static inline char sinkv_R = 0;
template <int &> static void *sinkf_R() { static char c; return &c; }
template <const int &> struct RC { static void *sink() { static char c; return &c; } };
template <const int &v> using aRC = RC<v>;
template <const int &> static inline char sinkv_RC = 0;
template <const int &> static void *sinkf_RC() { static char c; return &c; }
template <int *> struct P { static void *sink() { static char c; return &c; } };
template <int *v> using aP = P<v>;
template <int *> static inline char sinkv_P = 0;
template <int *> static void *sinkf_P() { static char c; return &c; }
template <auto> struct AV { static void *sink() { static char c; return &c; } };
template <auto v> using aAV = AV<v>;
template <auto> static inline char sinkv_AV = 0;
template <auto> static void *sinkf_AV() { static char c; return &c; }
template <auto &> struct AVR { static void *sink() { static char c; return &c; } };
template <auto &v> using aAVR = AVR<v>;
template <auto &> static inline char sinkv_AVR = 0;
template <auto &> static void *sinkf_AVR() { static char c; return &c; }
template <decltype(auto)> struct DA { static void *sink() { static char c; return &c; } };
template <decltype(auto) v> using aDA = DA<v>;
template <decltype(auto)> static inline char sinkv_DA = 0;
template <decltype(auto)> static void *sinkf_DA() { static char c; return &c; }
template <int &...> struct RP { static void *sink() { static char c; return &c; } };
template <int &...v> using aRP = RP<v...>;
template <int &...> static inline char sinkv_RP = 0;
template <int &...> static void *sinkf_RP() { static char c; return &c; }
template <auto...> struct AVP { static void *sink() { static char c; return &c; } };
template <auto...v> using aAVP = AVP<v...>;
template <auto...> static inline char sinkv_AVP = 0;
template <auto...> static void *sinkf_AVP() { static char c; return &c; }
};

namespace r0 { // local.fn.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(sinkf_R<s>()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r1 { // local.fn.RC
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(sinkf_RC<cs>()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r2 { // local.fn.P
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(sinkf_P<&s>()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r3 { // local.fn.Parr
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(sinkf_P<arr>()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r4 { // local.fn.AV
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(sinkf_AV<&s>()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r5 { // local.fn.AVarr
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(sinkf_AV<arr>()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r6 { // local.fn.AVR
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(sinkf_AVR<s>()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r7 { // local.fn.DA
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(sinkf_DA<(s)>()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r8 { // local.fn.DAarr
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(sinkf_DA<arr>()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r9 { // local.fn.RP
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(sinkf_RP<s, s2>()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r10 { // local.fn.AVP
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(sinkf_AVP<&s, arr>()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r11 { // member_inclass.fn.RC
template <class T> struct C { static const int cs = 1;
  static void *c() { return (void *)(sinkf_RC<cs>()); } };
template <class T> const int C<T>::cs;
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r12 { // type.constrained_fn.R
template <class U, int &r> concept CT = sizeof(R<r>) > 0;
template <int &r> void *k(CT<r> auto) { return R<r>::sink(); }
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return k<s>(0); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r13 { // mach.member_call_explicit.R
struct O { template <int &r> void *mf() { return R<r>::sink(); } };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return O().template mf<s>(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r14 { // mach.overloaded_fn.R
template <int &r> void *sinkf_ov() { return &r; } template <class U> void *sinkf_ov() { static char c; return &c; }
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return sinkf_ov<s>(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r15 { // mach.overloaded_fn.RC
template <const int &r> void *sinkf_ov(int = 0) { return (void *)&r; } template <class U> void *sinkf_ov() { static char c; return &c; }
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return sinkf_ov<cs>(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r16 { // mach.overloaded_fn_rev.R
template <class U> void *sinkf_ov() { static char c; return &c; } template <int &r> void *sinkf_ov() { return &r; }
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return sinkf_ov<s>(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r17 { // mach.overloaded_fn_rev.RC
template <class U> void *sinkf_ov() { static char c; return &c; } template <const int &r> void *sinkf_ov(int = 0) { return (void *)&r; }
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return sinkf_ov<cs>(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r18 { // mach.member_call_explicit.RC
struct O { template <const int &r> void *mf() { return RC<r>::sink(); } };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return O().template mf<cs>(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r19 { // mach.static_member_call_explicit.RC
struct O { template <const int &r> static void *smf() { return RC<r>::sink(); } };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return O::smf<cs>(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r20 { // mach.adl_only_fn.R
namespace N { struct A {}; template <int &r> void *adlf(A) { return R<r>::sink(); } }
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return adlf<s>(N::A()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r21 { // mach.adl_only_fn.RC
namespace N { struct A {}; template <const int &r> void *adlf(A) { return RC<r>::sink(); } }
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return adlf<cs>(N::A()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r22 { // mach.fn_address_init.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; void *(*p)() = &sinkf_R<s>; return p(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r23 { // mach.static_member_address.RC
struct O { template <const int &r> static void *smf() { return RC<r>::sink(); } };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; void *(*p)() = O::smf<cs>; return p(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r24 { // mach.operator_template_id.R
struct O { template <int &r> void *operator+(int) { return R<r>::sink(); } void *operator+(long) { return this; } };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return O() + 1 ? O().operator+ <s>(1) : nullptr; }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r25 { // mach.pack_expansion.RP
template <int &...r> void *c2() { return RP<r...>::sink(); }
template <class T> void *c() { static int s; static int s2; return c2<s, s2>(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r26 { // arg.subobject_elem.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return R<arr[1]>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r27 { // arg.subobject_member.R
struct St { int a, b; };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; static St st; return R<st.b>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r28 { // arg.subobject_member.RC
struct St { int a, b; };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; static const St st{1, 2}; return RC<st.b>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r29 { // arg.subobject_arith.P
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return P<arr + 1>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r30 { // arg.subobject_arith.AV
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return AV<arr + 1>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r31 { // arg.class_value_decay.S
struct S { int *p; }; template <S> struct XS { static void *sink() { static char c; return &c; } };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return XS<S{arr}>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
static int failed;
static void row(const char *name, bool distinct, bool expected) {
  if (distinct != expected) { std::printf("%s\n", name); ++failed; }
}
int main() {
  row("local.fn.R", r0::u1 != r0::u2, true);
  row("local.fn.RC", r1::u1 != r1::u2, true);
  row("local.fn.P", r2::u1 != r2::u2, true);
  row("local.fn.Parr", r3::u1 != r3::u2, true);
  row("local.fn.AV", r4::u1 != r4::u2, true);
  row("local.fn.AVarr", r5::u1 != r5::u2, true);
  row("local.fn.AVR", r6::u1 != r6::u2, true);
  row("local.fn.DA", r7::u1 != r7::u2, true);
  row("local.fn.DAarr", r8::u1 != r8::u2, true);
  row("local.fn.RP", r9::u1 != r9::u2, true);
  row("local.fn.AVP", r10::u1 != r10::u2, true);
  row("member_inclass.fn.RC", r11::u1 != r11::u2, true);
  row("type.constrained_fn.R", r12::u1 != r12::u2, true);
  row("mach.member_call_explicit.R", r13::u1 != r13::u2, true);
  row("mach.overloaded_fn.R", r14::u1 != r14::u2, true);
  row("mach.overloaded_fn.RC", r15::u1 != r15::u2, true);
  row("mach.overloaded_fn_rev.R", r16::u1 != r16::u2, true);
  row("mach.overloaded_fn_rev.RC", r17::u1 != r17::u2, true);
  row("mach.member_call_explicit.RC", r18::u1 != r18::u2, true);
  row("mach.static_member_call_explicit.RC", r19::u1 != r19::u2, true);
  row("mach.adl_only_fn.R", r20::u1 != r20::u2, true);
  row("mach.adl_only_fn.RC", r21::u1 != r21::u2, true);
  row("mach.fn_address_init.R", r22::u1 != r22::u2, true);
  row("mach.static_member_address.RC", r23::u1 != r23::u2, true);
  row("mach.operator_template_id.R", r24::u1 != r24::u2, true);
  row("mach.pack_expansion.RP", r25::u1 != r25::u2, true);
  row("arg.subobject_elem.R", r26::u1 != r26::u2, true);
  row("arg.subobject_member.R", r27::u1 != r27::u2, true);
  row("arg.subobject_member.RC", r28::u1 != r28::u2, true);
  row("arg.subobject_arith.P", r29::u1 != r29::u2, true);
  row("arg.subobject_arith.AV", r30::u1 != r30::u2, true);
  row("arg.class_value_decay.S", r31::u1 != r31::u2, true);
  std::printf("%d\n", failed);
}
