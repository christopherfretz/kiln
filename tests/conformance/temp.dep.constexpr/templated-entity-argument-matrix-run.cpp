// Route matrix for template arguments that designate a templated entity
// ([temp.dep.temp]/3, [temp.dep.constexpr]/5): every way such an argument
// reaches a template-id (rows; one namespace each, named in `main`) for a
// class, alias, variable and function template with a reference, pointer,
// `auto`, `decltype(auto)` and pack parameter. Each `sink` is one object
// per specialization, so two instantiations of the enclosing template
// name different specializations exactly when their results differ.
// These rows agree with clang 19 and 22 (the same symbols too:
// tests/mangle/templated_entity_template_arguments.cpp).
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ args: -w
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

namespace r0 { // local.class.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(R<s>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r1 { // member.class.R
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(R<s>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r2 { // depname.class.R
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template R<s>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r3 { // local.class.RC
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(RC<cs>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r4 { // member.class.RC
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(RC<cs>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r5 { // depname.class.RC
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template RC<cs>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r6 { // local.class.P
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(P<&s>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r7 { // member.class.P
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(P<&s>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r8 { // depname.class.P
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template P<&s>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r9 { // local.class.Parr
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(P<arr>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r10 { // member.class.Parr
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(P<arr>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r11 { // depname.class.Parr
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template P<arr>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r12 { // local.class.AV
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(AV<&s>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r13 { // member.class.AV
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(AV<&s>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r14 { // depname.class.AV
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template AV<&s>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r15 { // local.class.AVarr
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(AV<arr>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r16 { // member.class.AVarr
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(AV<arr>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r17 { // depname.class.AVarr
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template AV<arr>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r18 { // local.class.AVR
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(AVR<s>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r19 { // member.class.AVR
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(AVR<s>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r20 { // depname.class.AVR
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template AVR<s>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r21 { // local.class.DA
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(DA<(s)>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r22 { // member.class.DA
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(DA<(s)>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r23 { // depname.class.DA
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template DA<(s)>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r24 { // local.class.DAarr
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(DA<arr>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r25 { // member.class.DAarr
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(DA<arr>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r26 { // depname.class.DAarr
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template DA<arr>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r27 { // local.class.RP
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(RP<s, s2>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r28 { // member.class.RP
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(RP<s, s2>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r29 { // depname.class.RP
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template RP<s, s2>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r30 { // local.class.AVP
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(AVP<&s, arr>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r31 { // member.class.AVP
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(AVP<&s, arr>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r32 { // depname.class.AVP
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template AVP<&s, arr>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r33 { // member_inclass.class.RC
template <class T> struct C { static const int cs = 1;
  static void *c() { return (void *)(RC<cs>::sink()); } };
template <class T> const int C<T>::cs;
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r34 { // local.alias.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(aR<s>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r35 { // member.alias.R
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(aR<s>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r36 { // depname.alias.R
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template aR<s>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r37 { // local.alias.RC
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(aRC<cs>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r38 { // member.alias.RC
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(aRC<cs>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r39 { // depname.alias.RC
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template aRC<cs>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r40 { // local.alias.P
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(aP<&s>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r41 { // member.alias.P
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(aP<&s>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r42 { // depname.alias.P
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template aP<&s>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r43 { // local.alias.Parr
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(aP<arr>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r44 { // member.alias.Parr
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(aP<arr>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r45 { // depname.alias.Parr
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template aP<arr>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r46 { // local.alias.AV
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(aAV<&s>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r47 { // member.alias.AV
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(aAV<&s>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r48 { // depname.alias.AV
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template aAV<&s>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r49 { // local.alias.AVarr
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(aAV<arr>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r50 { // member.alias.AVarr
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(aAV<arr>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r51 { // depname.alias.AVarr
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template aAV<arr>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r52 { // local.alias.AVR
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(aAVR<s>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r53 { // member.alias.AVR
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(aAVR<s>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r54 { // depname.alias.AVR
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template aAVR<s>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r55 { // local.alias.DA
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(aDA<(s)>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r56 { // member.alias.DA
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(aDA<(s)>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r57 { // depname.alias.DA
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template aDA<(s)>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r58 { // local.alias.DAarr
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(aDA<arr>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r59 { // member.alias.DAarr
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(aDA<arr>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r60 { // depname.alias.DAarr
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template aDA<arr>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r61 { // local.alias.RP
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(aRP<s, s2>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r62 { // member.alias.RP
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(aRP<s, s2>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r63 { // depname.alias.RP
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template aRP<s, s2>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r64 { // local.alias.AVP
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(aAVP<&s, arr>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r65 { // member.alias.AVP
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(aAVP<&s, arr>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r66 { // depname.alias.AVP
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template aAVP<&s, arr>::sink()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r67 { // member_inclass.alias.RC
template <class T> struct C { static const int cs = 1;
  static void *c() { return (void *)(aRC<cs>::sink()); } };
template <class T> const int C<T>::cs;
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r68 { // local.var.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&sinkv_R<s>); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r69 { // member.var.R
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(&sinkv_R<s>); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r70 { // depname.var.R
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&M::template sinkv_R<s>); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r71 { // local.var.RC
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&sinkv_RC<cs>); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r72 { // member.var.RC
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(&sinkv_RC<cs>); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r73 { // depname.var.RC
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&M::template sinkv_RC<cs>); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r74 { // local.var.P
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&sinkv_P<&s>); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r75 { // member.var.P
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(&sinkv_P<&s>); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r76 { // depname.var.P
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&M::template sinkv_P<&s>); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r77 { // local.var.Parr
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&sinkv_P<arr>); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r78 { // member.var.Parr
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(&sinkv_P<arr>); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r79 { // depname.var.Parr
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&M::template sinkv_P<arr>); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r80 { // local.var.AV
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&sinkv_AV<&s>); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r81 { // member.var.AV
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(&sinkv_AV<&s>); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r82 { // depname.var.AV
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&M::template sinkv_AV<&s>); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r83 { // local.var.AVarr
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&sinkv_AV<arr>); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r84 { // member.var.AVarr
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(&sinkv_AV<arr>); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r85 { // depname.var.AVarr
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&M::template sinkv_AV<arr>); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r86 { // local.var.AVR
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&sinkv_AVR<s>); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r87 { // member.var.AVR
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(&sinkv_AVR<s>); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r88 { // depname.var.AVR
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&M::template sinkv_AVR<s>); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r89 { // local.var.DA
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&sinkv_DA<(s)>); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r90 { // member.var.DA
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(&sinkv_DA<(s)>); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r91 { // depname.var.DA
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&M::template sinkv_DA<(s)>); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r92 { // local.var.DAarr
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&sinkv_DA<arr>); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r93 { // member.var.DAarr
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(&sinkv_DA<arr>); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r94 { // depname.var.DAarr
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&M::template sinkv_DA<arr>); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r95 { // local.var.RP
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&sinkv_RP<s, s2>); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r96 { // member.var.RP
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(&sinkv_RP<s, s2>); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r97 { // depname.var.RP
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&M::template sinkv_RP<s, s2>); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r98 { // local.var.AVP
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&sinkv_AVP<&s, arr>); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r99 { // member.var.AVP
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(&sinkv_AVP<&s, arr>); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r100 { // depname.var.AVP
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(&M::template sinkv_AVP<&s, arr>); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r101 { // member_inclass.var.RC
template <class T> struct C { static const int cs = 1;
  static void *c() { return (void *)(&sinkv_RC<cs>); } };
template <class T> const int C<T>::cs;
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r102 { // member.fn.R
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(sinkf_R<s>()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r103 { // depname.fn.R
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template sinkf_R<s>()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r104 { // member.fn.RC
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(sinkf_RC<cs>()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r105 { // depname.fn.RC
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template sinkf_RC<cs>()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r106 { // member.fn.P
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(sinkf_P<&s>()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r107 { // depname.fn.P
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template sinkf_P<&s>()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r108 { // member.fn.Parr
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(sinkf_P<arr>()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r109 { // depname.fn.Parr
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template sinkf_P<arr>()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r110 { // member.fn.AV
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(sinkf_AV<&s>()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r111 { // depname.fn.AV
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template sinkf_AV<&s>()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r112 { // member.fn.AVarr
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(sinkf_AV<arr>()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r113 { // depname.fn.AVarr
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template sinkf_AV<arr>()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r114 { // member.fn.AVR
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(sinkf_AVR<s>()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r115 { // depname.fn.AVR
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template sinkf_AVR<s>()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r116 { // member.fn.DA
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(sinkf_DA<(s)>()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r117 { // depname.fn.DA
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template sinkf_DA<(s)>()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r118 { // member.fn.DAarr
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(sinkf_DA<arr>()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r119 { // depname.fn.DAarr
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template sinkf_DA<arr>()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r120 { // member.fn.RP
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(sinkf_RP<s, s2>()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r121 { // depname.fn.RP
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template sinkf_RP<s, s2>()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r122 { // member.fn.AVP
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(sinkf_AVP<&s, arr>()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r123 { // depname.fn.AVP
template <class T, class M> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(M::template sinkf_AVP<&s, arr>()); }
void *u1 = c<int, H>(); void *u2 = c<long, H>();
}
namespace r124 { // ttp.class.R
template <class T, template <int &> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<s>::sink()); }
void *u1 = c<int, R>(); void *u2 = c<long, R>();
}
namespace r125 { // ttp.alias.R
template <class T, template <int &> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<s>::sink()); }
void *u1 = c<int, aR>(); void *u2 = c<long, aR>();
}
namespace r126 { // ttp.class.RC
template <class T, template <const int &> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<cs>::sink()); }
void *u1 = c<int, RC>(); void *u2 = c<long, RC>();
}
namespace r127 { // ttp.alias.RC
template <class T, template <const int &> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<cs>::sink()); }
void *u1 = c<int, aRC>(); void *u2 = c<long, aRC>();
}
namespace r128 { // ttp.class.P
template <class T, template <int *> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<&s>::sink()); }
void *u1 = c<int, P>(); void *u2 = c<long, P>();
}
namespace r129 { // ttp.alias.P
template <class T, template <int *> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<&s>::sink()); }
void *u1 = c<int, aP>(); void *u2 = c<long, aP>();
}
namespace r130 { // ttp.class.Parr
template <class T, template <int *> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<arr>::sink()); }
void *u1 = c<int, P>(); void *u2 = c<long, P>();
}
namespace r131 { // ttp.alias.Parr
template <class T, template <int *> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<arr>::sink()); }
void *u1 = c<int, aP>(); void *u2 = c<long, aP>();
}
namespace r132 { // ttp.class.AV
template <class T, template <auto> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<&s>::sink()); }
void *u1 = c<int, AV>(); void *u2 = c<long, AV>();
}
namespace r133 { // ttp.alias.AV
template <class T, template <auto> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<&s>::sink()); }
void *u1 = c<int, aAV>(); void *u2 = c<long, aAV>();
}
namespace r134 { // ttp.class.AVarr
template <class T, template <auto> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<arr>::sink()); }
void *u1 = c<int, AV>(); void *u2 = c<long, AV>();
}
namespace r135 { // ttp.alias.AVarr
template <class T, template <auto> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<arr>::sink()); }
void *u1 = c<int, aAV>(); void *u2 = c<long, aAV>();
}
namespace r136 { // ttp.class.AVR
template <class T, template <auto &> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<s>::sink()); }
void *u1 = c<int, AVR>(); void *u2 = c<long, AVR>();
}
namespace r137 { // ttp.alias.AVR
template <class T, template <auto &> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<s>::sink()); }
void *u1 = c<int, aAVR>(); void *u2 = c<long, aAVR>();
}
namespace r138 { // ttp.class.DA
template <class T, template <decltype(auto)> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<(s)>::sink()); }
void *u1 = c<int, DA>(); void *u2 = c<long, DA>();
}
namespace r139 { // ttp.alias.DA
template <class T, template <decltype(auto)> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<(s)>::sink()); }
void *u1 = c<int, aDA>(); void *u2 = c<long, aDA>();
}
namespace r140 { // ttp.class.DAarr
template <class T, template <decltype(auto)> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<arr>::sink()); }
void *u1 = c<int, DA>(); void *u2 = c<long, DA>();
}
namespace r141 { // ttp.alias.DAarr
template <class T, template <decltype(auto)> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<arr>::sink()); }
void *u1 = c<int, aDA>(); void *u2 = c<long, aDA>();
}
namespace r142 { // ttp.class.RP
template <class T, template <int &...> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<s, s2>::sink()); }
void *u1 = c<int, RP>(); void *u2 = c<long, RP>();
}
namespace r143 { // ttp.alias.RP
template <class T, template <int &...> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<s, s2>::sink()); }
void *u1 = c<int, aRP>(); void *u2 = c<long, aRP>();
}
namespace r144 { // ttp.class.AVP
template <class T, template <auto...> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<&s, arr>::sink()); }
void *u1 = c<int, AVP>(); void *u2 = c<long, AVP>();
}
namespace r145 { // ttp.alias.AVP
template <class T, template <auto...> class TT> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return (void *)(TT<&s, arr>::sink()); }
void *u1 = c<int, aAVP>(); void *u2 = c<long, aAVP>();
}
namespace r146 { // nest.generic_lambda.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; auto l = [](auto) { return R<s>::sink(); }; return l(0); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r147 { // nest.generic_lambda.P
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; auto l = [](auto) { return P<&s>::sink(); }; return l(0); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r148 { // nest.lambda.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; auto l = [] { return R<s>::sink(); }; return l(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r149 { // nest.generic_lambda_own.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; auto l = [](auto) { static int in; return R<in>::sink(); }; return l(0); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r150 { // nest.lambda_in_lambda.RC
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; auto l = [](auto) { return [](auto) { return RC<cs>::sink(); }(0); }; return l(0); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r151 { // nest.local_class.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; struct L { static void *g() { return R<s>::sink(); } }; return L::g(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r152 { // nest.local_class.AVarr
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; struct L { static void *g() { return AV<arr>::sink(); } }; return L::g(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r153 { // nest.local_class_own.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; struct L { static void *g() { static int in; return R<in>::sink(); } }; return L::g(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r154 { // nest.local_class_base.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; struct L : R<s> {}; return L::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r155 { // nest.local_class_nsdmi.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; struct L { void *p = R<s>::sink(); }; return L().p; }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r156 { // nest.member_template.R
template <class T> struct C { template <class U> static void *c() { static int s; return R<s>::sink(); } };
void *u1 = C<int>::c<int>(); void *u2 = C<long>::c<int>(); void *u3 = C<int>::c<long>();
}
namespace r157 { // nest.member_of_member.RC
template <class T> struct C { static const int cs; template <class U> struct I { static void *c() { return RC<cs>::sink(); } }; };
template <class T> const int C<T>::cs = 1;
void *u1 = C<int>::I<int>::c(); void *u2 = C<long>::I<int>::c();
}
namespace r158 { // member.qualified.R
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(R<C::s>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r159 { // member.qualified_dep.R
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(R<C<T>::s>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r160 { // member.addr_qualified.P
template <class T> struct C { static int s; static int s2; static const int cs; static int arr[2];
  static void *c() { return (void *)(P<&C::s>::sink()); } };
template <class T> int C<T>::s; template <class T> int C<T>::s2;
template <class T> const int C<T>::cs = 1; template <class T> int C<T>::arr[2];
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r161 { // type.typedef.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; typedef R<s> U; return U::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r162 { // type.using.Parr
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; using U = P<arr>; return U::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r163 { // type.decltype.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return static_cast<decltype(R<s>::sink())>(R<s>::sink()); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r164 { // type.var_of_type.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; R<s> *p = nullptr; return p->sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r165 { // type.sizeof.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return sizeof(R<s>) ? R<s>::sink() : nullptr; }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r166 { // type.trailing_return.RC
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; auto l = []() -> RC<cs> * { return nullptr; }; return l()->sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r167 { // type.as_type_arg.R
template <class U> struct W { static void *sink() { return U::sink(); } };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return W<R<s>>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r168 { // type.as_type_arg.AVarr
template <class U> struct W { static void *sink() { return U::sink(); } };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return W<AV<arr>>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r169 { // type.ttp_and_ref.R
template <template <int &> class TT, int &r> struct TW { static void *sink() { return TT<r>::sink(); } };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return TW<R, s>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r170 { // type.requires_expr.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; if constexpr (requires { typename R<s>; R<s>::sink(); }) return R<s>::sink(); return nullptr; }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r171 { // type.concept_id.R
template <int &r> concept CR = sizeof(R<r>) > 0;
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; static_assert(CR<s>); if constexpr (CR<s>) return R<s>::sink(); return nullptr; }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r172 { // type.array_bound.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; int n[&s ? 1 : 2]; return sizeof(n) == sizeof(int) ? R<s>::sink() : nullptr; }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r173 { // type.new.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return new R<s>, R<s>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r174 { // mach.partial_spec.R
template <class U, int &r> struct Q; template <int &r> struct Q<int, r> { static void *sink() { static char c; return &c; } };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return Q<int, s>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r175 { // mach.partial_spec_deduced.Parr
template <class U> struct Q; template <int *p> struct Q<P<p>> { static void *sink() { return P<p>::sink(); } };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return Q<P<arr>>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r176 { // mach.var_partial_spec.R
template <class U, int &r> void *sinkv_Q = nullptr; template <int &r> void *sinkv_Q<int, r> = &r;
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return sinkv_Q<int, s>; }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r177 { // mach.later_default.R
template <int &r, class U = R<r>> struct D2 { static void *sink() { return U::sink(); } };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return D2<s>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r178 { // ctl.value.type_from_prior
template <class U, U v> struct D3 { static void *sink() { static char c; return &c; } };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return D3<int, cs>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r179 { // mach.type_from_prior.RC
template <class U, U v> struct D3 { static void *sink() { static char c; return &c; } };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return D3<const int &, cs>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r180 { // mach.type_from_prior.R
template <class U, U v> struct D3 { static void *sink() { static char c; return &c; } };
template <class T> void *c() { static int s; return D3<int &, s>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r181 { // mach.with_dependent_arg.R
template <class U, int &r> struct D4 { static void *sink() { static char c; return &c; } };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return D4<T, s>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r182 { // mach.with_dependent_arg.RC
template <class U, const int &r> struct D4 { static void *sink() { static char c; return &c; } };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return D4<T, cs>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r183 { // mach.ctad.R
template <int &r> struct K { K(R<r> *) {} static void *sink() { static char c; return &c; } };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; K k{(R<s> *)nullptr}; return k.sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r184 { // mach.deduced_from_call.Parr
template <int *p> void *ded(P<p> *) { return P<p>::sink(); }
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return ded((P<arr> *)nullptr); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r185 { // mach.fn_address.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return &sinkf_R<s> ? R<s>::sink() : nullptr; }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r186 { // mach.implicit_member_call.R
template <class T> struct C { static int s;
  template <int &r> static void *mf() { return R<r>::sink(); }
  template <int &r> void *nf() { return R<r>::sink(); }
  static void *c() { return mf<s>(); }
  void *d() { return nf<s>(); } };
template <class T> int C<T>::s;
void *u1 = C<int>::c(); void *u2 = C<long>::c(); void *u3 = C<int>().d(); void *u4 = C<long>().d();
}
namespace r187 { // mach.base_member_call.R
struct B { template <int &r> static void *mf() { return R<r>::sink(); } template <int &r> void *nf() { return R<r>::sink(); } };
template <class T> struct C : B { static int s;
  static void *c() { return mf<s>(); }
  void *d() { return this->nf<s>(); } };
template <class T> int C<T>::s;
void *u1 = C<int>::c(); void *u2 = C<long>::c(); void *u3 = C<int>().d(); void *u4 = C<long>().d();
}
namespace r188 { // mach.alias_of_alias.R
template <int &r> using A1 = R<r>; template <int &r> using AA = A1<r>;
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return AA<s>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r189 { // mach.alias_with_ttp.R
template <template <int &> class TT, int &r> using ATT = TT<r>;
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return ATT<R, s>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r190 { // mach.alias_takes_addr.P
template <int &r> using AX = P<&r>;
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return AX<s>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r191 { // mach.pack_of_types.AVP
template <class... Ts> void *c() { static int s; return AVP<&s, sizeof(Ts)...>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r192 { // mach.ttp_reformed.R
template <template <int &> class TT> struct Hold { template <class T> static void *c() { static int s; return TT<s>::sink(); } };
void *u1 = Hold<R>::c<int>(); void *u2 = Hold<R>::c<long>(); void *u3 = Hold<aR>::c<int>();
}
namespace r193 { // arg.constexpr_ptr.P
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; static constexpr int *p = &s; return P<p>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r194 { // arg.constexpr_ptr_decay.P
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; static constexpr int *p = arr; return P<p>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r195 { // arg.constexpr_ref.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; static constexpr int &rr = s; return R<rr>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r196 { // arg.ref_var.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; static int &rr = s; return R<rr>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r197 { // arg.subobject_member_local_type.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; static struct St { int a, b; } st; return R<st.b>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r198 { // arg.subobject_elem_addr.P
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return P<&arr[1]>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r199 { // arg.class_value_addr.S
struct S { int *p; }; template <S> struct XS { static void *sink() { static char c; return &c; } };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return XS<S{&s}>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r200 { // arg.through_call_addr.P
constexpr int *id(int *p) { return p; }
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return P<id(&s)>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r201 { // arg.through_call_decay.P
constexpr int *id(int *p) { return p; }
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return P<id(arr)>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r202 { // arg.through_member_call.P
template <class T> struct C { static int s; static constexpr int *addr() { return &s; }
  static void *c() { return P<addr()>::sink(); } };
template <class T> int C<T>::s;
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r203 { // arg.paren.R
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return R<(s)>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r204 { // arg.paren_addr.P
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return P<(&s)>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r205 { // arg.addr_paren.P
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return P<&(s)>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r206 { // arg.local_extern.R
int e;
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; extern int e; return R<e>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r207 { // arg.local_extern.P
int e;
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; extern int e; return P<&e>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r208 { // arg.global_control.R
int g;
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return R<g>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r209 { // arg.static_member_fn.PF
template <void (*)()> struct PF { static void *sink() { static char c; return &c; } };
template <class T> struct C { static void sf(); static void *c() { return PF<sf>::sink(); } };
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r210 { // arg.static_member_fn_addr.PF
template <void (*)()> struct PF { static void *sink() { static char c; return &c; } };
template <class T> struct C { static void sf(); static void *c() { return PF<&sf>::sink(); } };
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r211 { // arg.static_member_fn.RF
template <void (&)()> struct RF { static void *sink() { static char c; return &c; } };
template <class T> struct C { static void sf(); static void *c() { return RF<sf>::sink(); } };
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r212 { // arg.static_member_fn.AV
template <class T> struct C { static void sf(); static void *c() { return AV<sf>::sink(); } };
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r213 { // arg.member_fn_ptr.MF
template <class T> struct C { void mf(); static void *c(); };
template <auto> struct MF { static void *sink() { static char c; return &c; } };
template <class T> void *C<T>::c() { return MF<&C::mf>::sink(); }
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r214 { // arg.local_class_fn.PF
template <void (*)()> struct PF { static void *sink() { static char c; return &c; } };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; struct L { static void lf() {} }; return PF<L::lf>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r215 { // arg.local_class_fn_addr.PF
template <void (*)()> struct PF { static void *sink() { static char c; return &c; } };
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; struct L { static void lf() {} }; return PF<&L::lf>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r216 { // ctl.value.constexpr
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; static constexpr int N = 3; return V<N>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r217 { // ctl.value.const
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; return V<cs>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r218 { // ctl.value.auto
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; static constexpr int N = 3; return AV<N>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r219 { // ctl.value.decltype_auto
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; static constexpr int N = 3; return DA<N>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r220 { // ctl.value.alias_auto
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; static constexpr int N = 3; return aAV<N>::sink(); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r221 { // ctl.value.member_const
template <class T> struct C { static const int cs = 1;
  static void *c() { return (void *)(V<cs>::sink()); } };
template <class T> const int C<T>::cs;
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r222 { // ctl.value.same_type_in_definition
template <class U> void *same(U *, U *) { return U::sink(); }
template <class T> void *c() { static int s; static int s2; static const int cs = 1; static int arr[2]; static constexpr int N = 3; V<N> *p = (V<3> *)nullptr; return same(p, (V<3> *)nullptr); }
void *u1 = c<int>(); void *u2 = c<long>();
}
namespace r223 { // ctl.value.declaration_matching
template <class T> struct C { static constexpr int N = 3; static V<N> *c(); };
template <class T> V<3> *C<T>::c() { return (V<3> *)V<N>::sink(); }
void *u1 = C<int>::c(); void *u2 = C<long>::c();
}
namespace r224 { // mach.declaration_matching.R
template <class T> struct C { static int s; static R<s> *c(); auto d() -> R<s> *; static P<&s> *e(); };
template <class T> int C<T>::s;
template <class T> R<C<T>::s> *C<T>::c() { return (R<C<T>::s> *)R<s>::sink(); }
template <class T> auto C<T>::d() -> R<s> * { return (R<C::s> *)R<s>::sink(); }
template <class T> P<&C<T>::s> *C<T>::e() { return (P<&s> *)P<&s>::sink(); }
void *u1 = C<int>::c(); void *u2 = C<long>::c(); void *u3 = C<int>::e(); void *u4 = C<long>::e();
}
static int failed;
static void row(const char *name, bool distinct, bool expected) {
  if (distinct != expected) { std::printf("%s\n", name); ++failed; }
}
int main() {
  row("local.class.R", r0::u1 != r0::u2, true);
  row("member.class.R", r1::u1 != r1::u2, true);
  row("depname.class.R", r2::u1 != r2::u2, true);
  row("local.class.RC", r3::u1 != r3::u2, true);
  row("member.class.RC", r4::u1 != r4::u2, true);
  row("depname.class.RC", r5::u1 != r5::u2, true);
  row("local.class.P", r6::u1 != r6::u2, true);
  row("member.class.P", r7::u1 != r7::u2, true);
  row("depname.class.P", r8::u1 != r8::u2, true);
  row("local.class.Parr", r9::u1 != r9::u2, true);
  row("member.class.Parr", r10::u1 != r10::u2, true);
  row("depname.class.Parr", r11::u1 != r11::u2, true);
  row("local.class.AV", r12::u1 != r12::u2, true);
  row("member.class.AV", r13::u1 != r13::u2, true);
  row("depname.class.AV", r14::u1 != r14::u2, true);
  row("local.class.AVarr", r15::u1 != r15::u2, true);
  row("member.class.AVarr", r16::u1 != r16::u2, true);
  row("depname.class.AVarr", r17::u1 != r17::u2, true);
  row("local.class.AVR", r18::u1 != r18::u2, true);
  row("member.class.AVR", r19::u1 != r19::u2, true);
  row("depname.class.AVR", r20::u1 != r20::u2, true);
  row("local.class.DA", r21::u1 != r21::u2, true);
  row("member.class.DA", r22::u1 != r22::u2, true);
  row("depname.class.DA", r23::u1 != r23::u2, true);
  row("local.class.DAarr", r24::u1 != r24::u2, true);
  row("member.class.DAarr", r25::u1 != r25::u2, true);
  row("depname.class.DAarr", r26::u1 != r26::u2, true);
  row("local.class.RP", r27::u1 != r27::u2, true);
  row("member.class.RP", r28::u1 != r28::u2, true);
  row("depname.class.RP", r29::u1 != r29::u2, true);
  row("local.class.AVP", r30::u1 != r30::u2, true);
  row("member.class.AVP", r31::u1 != r31::u2, true);
  row("depname.class.AVP", r32::u1 != r32::u2, true);
  row("member_inclass.class.RC", r33::u1 != r33::u2, true);
  row("local.alias.R", r34::u1 != r34::u2, true);
  row("member.alias.R", r35::u1 != r35::u2, true);
  row("depname.alias.R", r36::u1 != r36::u2, true);
  row("local.alias.RC", r37::u1 != r37::u2, true);
  row("member.alias.RC", r38::u1 != r38::u2, true);
  row("depname.alias.RC", r39::u1 != r39::u2, true);
  row("local.alias.P", r40::u1 != r40::u2, true);
  row("member.alias.P", r41::u1 != r41::u2, true);
  row("depname.alias.P", r42::u1 != r42::u2, true);
  row("local.alias.Parr", r43::u1 != r43::u2, true);
  row("member.alias.Parr", r44::u1 != r44::u2, true);
  row("depname.alias.Parr", r45::u1 != r45::u2, true);
  row("local.alias.AV", r46::u1 != r46::u2, true);
  row("member.alias.AV", r47::u1 != r47::u2, true);
  row("depname.alias.AV", r48::u1 != r48::u2, true);
  row("local.alias.AVarr", r49::u1 != r49::u2, true);
  row("member.alias.AVarr", r50::u1 != r50::u2, true);
  row("depname.alias.AVarr", r51::u1 != r51::u2, true);
  row("local.alias.AVR", r52::u1 != r52::u2, true);
  row("member.alias.AVR", r53::u1 != r53::u2, true);
  row("depname.alias.AVR", r54::u1 != r54::u2, true);
  row("local.alias.DA", r55::u1 != r55::u2, true);
  row("member.alias.DA", r56::u1 != r56::u2, true);
  row("depname.alias.DA", r57::u1 != r57::u2, true);
  row("local.alias.DAarr", r58::u1 != r58::u2, true);
  row("member.alias.DAarr", r59::u1 != r59::u2, true);
  row("depname.alias.DAarr", r60::u1 != r60::u2, true);
  row("local.alias.RP", r61::u1 != r61::u2, true);
  row("member.alias.RP", r62::u1 != r62::u2, true);
  row("depname.alias.RP", r63::u1 != r63::u2, true);
  row("local.alias.AVP", r64::u1 != r64::u2, true);
  row("member.alias.AVP", r65::u1 != r65::u2, true);
  row("depname.alias.AVP", r66::u1 != r66::u2, true);
  row("member_inclass.alias.RC", r67::u1 != r67::u2, true);
  row("local.var.R", r68::u1 != r68::u2, true);
  row("member.var.R", r69::u1 != r69::u2, true);
  row("depname.var.R", r70::u1 != r70::u2, true);
  row("local.var.RC", r71::u1 != r71::u2, true);
  row("member.var.RC", r72::u1 != r72::u2, true);
  row("depname.var.RC", r73::u1 != r73::u2, true);
  row("local.var.P", r74::u1 != r74::u2, true);
  row("member.var.P", r75::u1 != r75::u2, true);
  row("depname.var.P", r76::u1 != r76::u2, true);
  row("local.var.Parr", r77::u1 != r77::u2, true);
  row("member.var.Parr", r78::u1 != r78::u2, true);
  row("depname.var.Parr", r79::u1 != r79::u2, true);
  row("local.var.AV", r80::u1 != r80::u2, true);
  row("member.var.AV", r81::u1 != r81::u2, true);
  row("depname.var.AV", r82::u1 != r82::u2, true);
  row("local.var.AVarr", r83::u1 != r83::u2, true);
  row("member.var.AVarr", r84::u1 != r84::u2, true);
  row("depname.var.AVarr", r85::u1 != r85::u2, true);
  row("local.var.AVR", r86::u1 != r86::u2, true);
  row("member.var.AVR", r87::u1 != r87::u2, true);
  row("depname.var.AVR", r88::u1 != r88::u2, true);
  row("local.var.DA", r89::u1 != r89::u2, true);
  row("member.var.DA", r90::u1 != r90::u2, true);
  row("depname.var.DA", r91::u1 != r91::u2, true);
  row("local.var.DAarr", r92::u1 != r92::u2, true);
  row("member.var.DAarr", r93::u1 != r93::u2, true);
  row("depname.var.DAarr", r94::u1 != r94::u2, true);
  row("local.var.RP", r95::u1 != r95::u2, true);
  row("member.var.RP", r96::u1 != r96::u2, true);
  row("depname.var.RP", r97::u1 != r97::u2, true);
  row("local.var.AVP", r98::u1 != r98::u2, true);
  row("member.var.AVP", r99::u1 != r99::u2, true);
  row("depname.var.AVP", r100::u1 != r100::u2, true);
  row("member_inclass.var.RC", r101::u1 != r101::u2, true);
  row("member.fn.R", r102::u1 != r102::u2, true);
  row("depname.fn.R", r103::u1 != r103::u2, true);
  row("member.fn.RC", r104::u1 != r104::u2, true);
  row("depname.fn.RC", r105::u1 != r105::u2, true);
  row("member.fn.P", r106::u1 != r106::u2, true);
  row("depname.fn.P", r107::u1 != r107::u2, true);
  row("member.fn.Parr", r108::u1 != r108::u2, true);
  row("depname.fn.Parr", r109::u1 != r109::u2, true);
  row("member.fn.AV", r110::u1 != r110::u2, true);
  row("depname.fn.AV", r111::u1 != r111::u2, true);
  row("member.fn.AVarr", r112::u1 != r112::u2, true);
  row("depname.fn.AVarr", r113::u1 != r113::u2, true);
  row("member.fn.AVR", r114::u1 != r114::u2, true);
  row("depname.fn.AVR", r115::u1 != r115::u2, true);
  row("member.fn.DA", r116::u1 != r116::u2, true);
  row("depname.fn.DA", r117::u1 != r117::u2, true);
  row("member.fn.DAarr", r118::u1 != r118::u2, true);
  row("depname.fn.DAarr", r119::u1 != r119::u2, true);
  row("member.fn.RP", r120::u1 != r120::u2, true);
  row("depname.fn.RP", r121::u1 != r121::u2, true);
  row("member.fn.AVP", r122::u1 != r122::u2, true);
  row("depname.fn.AVP", r123::u1 != r123::u2, true);
  row("ttp.class.R", r124::u1 != r124::u2, true);
  row("ttp.alias.R", r125::u1 != r125::u2, true);
  row("ttp.class.RC", r126::u1 != r126::u2, true);
  row("ttp.alias.RC", r127::u1 != r127::u2, true);
  row("ttp.class.P", r128::u1 != r128::u2, true);
  row("ttp.alias.P", r129::u1 != r129::u2, true);
  row("ttp.class.Parr", r130::u1 != r130::u2, true);
  row("ttp.alias.Parr", r131::u1 != r131::u2, true);
  row("ttp.class.AV", r132::u1 != r132::u2, true);
  row("ttp.alias.AV", r133::u1 != r133::u2, true);
  row("ttp.class.AVarr", r134::u1 != r134::u2, true);
  row("ttp.alias.AVarr", r135::u1 != r135::u2, true);
  row("ttp.class.AVR", r136::u1 != r136::u2, true);
  row("ttp.alias.AVR", r137::u1 != r137::u2, true);
  row("ttp.class.DA", r138::u1 != r138::u2, true);
  row("ttp.alias.DA", r139::u1 != r139::u2, true);
  row("ttp.class.DAarr", r140::u1 != r140::u2, true);
  row("ttp.alias.DAarr", r141::u1 != r141::u2, true);
  row("ttp.class.RP", r142::u1 != r142::u2, true);
  row("ttp.alias.RP", r143::u1 != r143::u2, true);
  row("ttp.class.AVP", r144::u1 != r144::u2, true);
  row("ttp.alias.AVP", r145::u1 != r145::u2, true);
  row("nest.generic_lambda.R", r146::u1 != r146::u2, true);
  row("nest.generic_lambda.P", r147::u1 != r147::u2, true);
  row("nest.lambda.R", r148::u1 != r148::u2, true);
  row("nest.generic_lambda_own.R", r149::u1 != r149::u2, true);
  row("nest.lambda_in_lambda.RC", r150::u1 != r150::u2, true);
  row("nest.local_class.R", r151::u1 != r151::u2, true);
  row("nest.local_class.AVarr", r152::u1 != r152::u2, true);
  row("nest.local_class_own.R", r153::u1 != r153::u2, true);
  row("nest.local_class_base.R", r154::u1 != r154::u2, true);
  row("nest.local_class_nsdmi.R", r155::u1 != r155::u2, true);
  row("nest.member_template.R", r156::u1 != r156::u2, true);
  row("nest.member_template.R", r156::u1 != r156::u3, true);
  row("nest.member_template.R", r156::u2 != r156::u3, true);
  row("nest.member_of_member.RC", r157::u1 != r157::u2, true);
  row("member.qualified.R", r158::u1 != r158::u2, true);
  row("member.qualified_dep.R", r159::u1 != r159::u2, true);
  row("member.addr_qualified.P", r160::u1 != r160::u2, true);
  row("type.typedef.R", r161::u1 != r161::u2, true);
  row("type.using.Parr", r162::u1 != r162::u2, true);
  row("type.decltype.R", r163::u1 != r163::u2, true);
  row("type.var_of_type.R", r164::u1 != r164::u2, true);
  row("type.sizeof.R", r165::u1 != r165::u2, true);
  row("type.trailing_return.RC", r166::u1 != r166::u2, true);
  row("type.as_type_arg.R", r167::u1 != r167::u2, true);
  row("type.as_type_arg.AVarr", r168::u1 != r168::u2, true);
  row("type.ttp_and_ref.R", r169::u1 != r169::u2, true);
  row("type.requires_expr.R", r170::u1 != r170::u2, true);
  row("type.concept_id.R", r171::u1 != r171::u2, true);
  row("type.array_bound.R", r172::u1 != r172::u2, true);
  row("type.new.R", r173::u1 != r173::u2, true);
  row("mach.partial_spec.R", r174::u1 != r174::u2, true);
  row("mach.partial_spec_deduced.Parr", r175::u1 != r175::u2, true);
  row("mach.var_partial_spec.R", r176::u1 != r176::u2, true);
  row("mach.later_default.R", r177::u1 != r177::u2, true);
  row("ctl.value.type_from_prior", r178::u1 != r178::u2, false);
  row("mach.type_from_prior.RC", r179::u1 != r179::u2, true);
  row("mach.type_from_prior.R", r180::u1 != r180::u2, true);
  row("mach.with_dependent_arg.R", r181::u1 != r181::u2, true);
  row("mach.with_dependent_arg.RC", r182::u1 != r182::u2, true);
  row("mach.ctad.R", r183::u1 != r183::u2, true);
  row("mach.deduced_from_call.Parr", r184::u1 != r184::u2, true);
  row("mach.fn_address.R", r185::u1 != r185::u2, true);
  row("mach.implicit_member_call.R", r186::u1 != r186::u2, true);
  row("mach.implicit_member_call.R", r186::u3 != r186::u4, true);
  row("mach.base_member_call.R", r187::u1 != r187::u2, true);
  row("mach.base_member_call.R", r187::u3 != r187::u4, true);
  row("mach.alias_of_alias.R", r188::u1 != r188::u2, true);
  row("mach.alias_with_ttp.R", r189::u1 != r189::u2, true);
  row("mach.alias_takes_addr.P", r190::u1 != r190::u2, true);
  row("mach.pack_of_types.AVP", r191::u1 != r191::u2, true);
  row("mach.ttp_reformed.R", r192::u1 != r192::u2, true);
  row("mach.ttp_reformed.R", r192::u1 != r192::u3, true);
  row("mach.ttp_reformed.R", r192::u2 != r192::u3, true);
  row("arg.constexpr_ptr.P", r193::u1 != r193::u2, true);
  row("arg.constexpr_ptr_decay.P", r194::u1 != r194::u2, true);
  row("arg.constexpr_ref.R", r195::u1 != r195::u2, true);
  row("arg.ref_var.R", r196::u1 != r196::u2, true);
  row("arg.subobject_member_local_type.R", r197::u1 != r197::u2, true);
  row("arg.subobject_elem_addr.P", r198::u1 != r198::u2, true);
  row("arg.class_value_addr.S", r199::u1 != r199::u2, true);
  row("arg.through_call_addr.P", r200::u1 != r200::u2, true);
  row("arg.through_call_decay.P", r201::u1 != r201::u2, true);
  row("arg.through_member_call.P", r202::u1 != r202::u2, true);
  row("arg.paren.R", r203::u1 != r203::u2, true);
  row("arg.paren_addr.P", r204::u1 != r204::u2, true);
  row("arg.addr_paren.P", r205::u1 != r205::u2, true);
  row("arg.local_extern.R", r206::u1 != r206::u2, false);
  row("arg.local_extern.P", r207::u1 != r207::u2, false);
  row("arg.global_control.R", r208::u1 != r208::u2, false);
  row("arg.static_member_fn.PF", r209::u1 != r209::u2, true);
  row("arg.static_member_fn_addr.PF", r210::u1 != r210::u2, true);
  row("arg.static_member_fn.RF", r211::u1 != r211::u2, true);
  row("arg.static_member_fn.AV", r212::u1 != r212::u2, true);
  row("arg.member_fn_ptr.MF", r213::u1 != r213::u2, true);
  row("arg.local_class_fn.PF", r214::u1 != r214::u2, true);
  row("arg.local_class_fn_addr.PF", r215::u1 != r215::u2, true);
  row("ctl.value.constexpr", r216::u1 != r216::u2, false);
  row("ctl.value.const", r217::u1 != r217::u2, false);
  row("ctl.value.auto", r218::u1 != r218::u2, false);
  row("ctl.value.decltype_auto", r219::u1 != r219::u2, false);
  row("ctl.value.alias_auto", r220::u1 != r220::u2, false);
  row("ctl.value.member_const", r221::u1 != r221::u2, false);
  row("ctl.value.same_type_in_definition", r222::u1 != r222::u2, false);
  row("ctl.value.declaration_matching", r223::u1 != r223::u2, false);
  row("mach.declaration_matching.R", r224::u1 != r224::u2, true);
  row("mach.declaration_matching.R", r224::u3 != r224::u4, true);
  std::printf("%d\n", failed);
}
