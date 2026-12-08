// [dcl.attr.deprecated]/4, [temp.alias]/2 (WP-4892): an alias template
// definition discards delayed deprecation and unavailable diagnostics for
// non-dependent entities named in its template head or type-id, matching
// clang 19 and 22, while dependent specializations at use, non-template
// alias-declarations, and surrounding declarations still diagnose.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 66:6 warning "'C<int>' is deprecated: c"
//@ diag: 31:30 note "'C<int>' has been explicitly marked deprecated here"
//@ diag: 64:23 warning "'C<int>' is deprecated: c"
//@ diag: 31:30 note "'C<int>' has been explicitly marked deprecated here"
//@ diag: 83:19 warning "'C<int>' is deprecated: c"
//@ diag: 85:3 note "in instantiation of template type alias 'XD' requested here"
//@ diag: 31:30 note "'C<int>' has been explicitly marked deprecated here"
//@ diag: 55:21 warning "'C<int>' is deprecated: c"
//@ diag: 86:6 note "in instantiation of template type alias 'XD' requested here"
//@ diag: 31:30 note "'C<int>' has been explicitly marked deprecated here"
//@ diag: 90:18 warning "'C<int>' is deprecated: c"
//@ diag: 31:30 note "'C<int>' has been explicitly marked deprecated here"
//@ diag: 91:30 warning "'C<int>' is deprecated: c"
//@ diag: 31:30 note "'C<int>' has been explicitly marked deprecated here"
//@ diag: 92:43 warning "'C<int>' is deprecated: c"
//@ diag: 31:30 note "'C<int>' has been explicitly marked deprecated here"
//@ diag: 93:49 warning "'C<int>' is deprecated: c"
//@ diag: 31:30 note "'C<int>' has been explicitly marked deprecated here"

struct [[deprecated("d")]] D {};
namespace [[deprecated("ns")]] DN { struct S {}; }
template<class U> struct [[deprecated("top")]] TopC {};
struct S {
  template<class U> struct [[deprecated("c")]] C {};
  template<class U> struct __attribute__((unavailable("u"))) UC {};
  struct [[deprecated("m")]] M {};
  using TD [[deprecated("t")]] = int;
};

template<class T> using X = S::C<int>;
template<class T> using X2 = TopC<int>;
template<class T> using AD = D;
template<class T> using ADN = DN::S;
template<class T> using AM = S::M;
template<class T> using ATD = S::TD;
template<class T> using DX [[deprecated("dx")]] = S::C<int>;
template<class T = S::C<int>> using H = int;
template<class T> using UX = S::UC<int>;

namespace N { template<class T> using NX = S::C<int>; }
extern "C++" { template<class T> using EX = S::C<int>; }

struct M {
  template<class T> using X = S::C<int>;
  template<class T> using UX = S::UC<int>;
  template<class T> using DX [[deprecated("dx")]] = S::C<int>;
  template<class T = S::C<int>> using MH = int;
  template<class T> using XD = S::C<T>;
};

template<class V> struct MT {
  template<class T> using X = S::C<int>;
  template<class T> using UX = S::UC<int>;
};
MT<int> mt;

template<class T = S::C<int>> struct Outer {
  template<class U> using X = S::C<int>;
  S::C<int> after_x;
};

X<int> x1;
X2<int> x2;
M::X<int> mx;
MT<int>::X<int> mtx;
UX<int> ux;
M::UX<int> mux;
MT<int>::UX<int> mtux;
void use_non_dep() {
  X<int> xf;
  M::X<int> mxf;
  MT<int>::X<int> mtxf;
  (void)xf; (void)mxf; (void)mtxf;
}

template<class T> using XD = S::C<T>;
void use_dep() {
  XD<int> xd;
  M::XD<int> mxd;
  (void)xd; (void)mxd;
}

using Plain = S::C<int>;
struct M2 { using Plain = S::C<int>; };
void use_local_alias() { using Local = S::C<int>; }
template<class V> struct MT2 { using Plain = S::C<int>; };
MT2<int> mt2;
