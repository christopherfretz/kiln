// Route matrix for template arguments that designate a templated entity
// ([temp.dep.temp]/3, [temp.dep.constexpr]/5): every way such an argument
// reaches a template-id (rows; one namespace each, named in `main`) for a
// class, alias, variable and function template with a reference, pointer,
// `auto`, `decltype(auto)` and pack parameter. Each `sink` is one object
// per specialization, so two instantiations of the enclosing template
// name different specializations exactly when their results differ.
// The rows clang decides the same way: its symbols are the oracle.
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
