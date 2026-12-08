// [dcl.attr.deprecated]/4, [temp.alias]/2 (WP-4892): an alias template
// naming a non-dependent unavailable class template specialization does not
// diagnose at definition or use, while a non-template alias-declaration or a
// dependent specialization substituted at use still diagnoses.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 27:19 error "'UC<int>' is unavailable: u"
//@ diag: 29:3 note "in instantiation of template type alias 'UXD' requested here"
//@ diag: 18:62 note "'UC<int>' has been explicitly marked unavailable here"
//@ diag: 32:19 error "'UC<int>' is unavailable: u"
//@ diag: 18:62 note "'UC<int>' has been explicitly marked unavailable here"
//@ diag: 33:31 error "'UC<int>' is unavailable: u"
//@ diag: 18:62 note "'UC<int>' has been explicitly marked unavailable here"
//@ diag: 34:38 error "'UC<int>' is unavailable: u"
//@ diag: 18:62 note "'UC<int>' has been explicitly marked unavailable here"

struct S {
  template<class U> struct __attribute__((unavailable("u"))) UC {};
};

template<class T> using UX = S::UC<int>;
struct M { template<class T> using UX = S::UC<int>; };
template<class V> struct MT { template<class T> using UX = S::UC<int>; };
MT<int> mt;
UX<int> ux;

template<class T> using UXD = S::UC<T>;
void use_dep() {
  UXD<int> uxd;
  (void)uxd;
}
using PlainU = S::UC<int>;
struct M2 { using PlainU = S::UC<int>; };
void use_local() { using LocalU = S::UC<int>; }
