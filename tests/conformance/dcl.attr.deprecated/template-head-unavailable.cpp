// [dcl.attr.deprecated]/4, [temp.param], [temp.alias] (WP-4854):
// `__attribute__((unavailable))` suppresses both unavailable and deprecated
// uses in template-heads (namespace and class scope), whereas `[[deprecated]]`
// does not suppress an unavailable use in a function template head.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 21:20 error "'Unavail' is unavailable"
//@ diag: 15:37 note "'Unavail' has been explicitly marked unavailable here"
//@ diag: 31:22 error "'Unavail' is unavailable"
//@ diag: 15:37 note "'Unavail' has been explicitly marked unavailable here"
//@ diag: 34:22 error "'Unavail' is unavailable"
//@ diag: 15:37 note "'Unavail' has been explicitly marked unavailable here"

struct [[deprecated]] Old {};
struct __attribute__((unavailable)) Unavail {};
template<class T> using DU __attribute__((unavailable)) = T;

template<class T = Unavail> __attribute__((unavailable)) void uf1();
template<class T = DU<int>> __attribute__((unavailable)) void uf2();
template<class T = Old> __attribute__((unavailable)) void uf3();
template<class T = Unavail> [[deprecated]] void uf_err();

template<class T> using UA1 __attribute__((unavailable)) = Unavail;
template<class T> using UA2 __attribute__((unavailable)) = DU<int>;
template<class T = Unavail> using UA3 __attribute__((unavailable)) = T;

struct S {
  template<class T = Unavail> __attribute__((unavailable)) void umf1();
  template<class T = DU<int>> __attribute__((unavailable)) void umf2();
  template<class T = Old> __attribute__((unavailable)) void umf3();
  template<class T = Unavail> [[deprecated]] void umf_err();

  template<class T = Unavail> __attribute__((unavailable)) static int umv1;
  template<class T = Unavail> [[deprecated]] static int umv_err;

  template<class T> using UMA1 __attribute__((unavailable)) = Unavail;
  template<class T = Unavail> using UMA2 __attribute__((unavailable)) = T;
};
