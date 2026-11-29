// [temp.friend]/5, [temp.over.link]/6, [temp.constr.decl]: a member friend
// class template declaration (`template<class T> template<...> friend struct
// O<T>::In;`) whose qualifier names a primary class template or partial
// specialization pattern (including through a nested class path) must have an
// inner template-head equivalent to the target member class template's head,
// and an inner head naming a non-template member class is ill-formed. A
// mismatch is diagnosed at the declaration and grants no access.
// clang 19 and 22 diagnose every case identically; GCC 14 and 16 accept
// mismatched heads in a non-template befriending class (GCC bug).
//@ skip(gcc): GCC accepts mismatching [temp.friend]/5 member class template friend heads in a non-template class
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 80:36 error "template parameter has a different kind in template redeclaration"
//@ diag: 60:19 note "previous template declaration is here"
//@ diag: 82:22 error "too many template parameters in template redeclaration"
//@ diag: 60:3 note "previous template declaration is here"
//@ diag: 83:22 error "too few template parameters in template redeclaration"
//@ diag: 61:3 note "previous template declaration is here"
//@ diag: 85:41 error "template type parameter pack conflicts with previous template type parameter"
//@ diag: 60:19 note "previous template type parameter declared here"
//@ diag: 86:38 error "template type parameter conflicts with previous template type parameter pack"
//@ diag: 62:22 note "previous template type parameter pack declared here"
//@ diag: 88:37 error "template non-type parameter has a different type 'long' in template redeclaration"
//@ diag: 63:17 note "previous non-type template parameter with type 'int' is here"
//@ diag: 89:36 error "template non-type parameter has a different type 'int' in template redeclaration"
//@ diag: 64:15 note "previous non-type template parameter with type 'T' is here"
//@ diag: 90:34 error "template non-type parameter has a different type 'T' in template redeclaration"
//@ diag: 63:17 note "previous non-type template parameter with type 'int' is here"
//@ diag: 92:45 error "template parameter has a different kind in template template parameter redeclaration"
//@ diag: 65:28 note "previous template template parameter is here"
//@ diag: 94:32 error "type constraint differs in template redeclaration"
//@ diag: 60:13 note "previous template declaration is here"
//@ diag: 95:32 error "type constraint differs in template redeclaration"
//@ diag: 66:13 note "previous template declaration is here"
//@ diag: 96:32 error "type constraint differs in template redeclaration"
//@ diag: 66:13 note "previous template declaration is here"
//@ diag: 98:50 error "requires clause differs in template redeclaration"
//@ diag: 60:3 note "previous template declaration is here"
//@ diag: 99:22 error "requires clause differs in template redeclaration"
//@ diag: 67:31 note "previous template declaration is here"
//@ diag: 100:32 error "type constraint differs in template redeclaration"
//@ diag: 67:13 note "previous template declaration is here"
//@ diag: 102:61 error "redefinition of 'Plain' as different kind of symbol"
//@ diag: 68:10 note "previous definition is here"
//@ diag: 104:38 error "template parameter has a different kind in template redeclaration"
//@ diag: 75:17 note "previous template declaration is here"
//@ diag: 106:36 error "template parameter has a different kind in template redeclaration"
//@ diag: 70:21 note "previous template declaration is here"
//@ diag: 110:83 error "'x' is a private member of 'S'"
//@ diag: 107:7 note "implicitly declared private here"
//@ diag: 111:88 error "'x' is a private member of 'S'"
//@ diag: 107:7 note "implicitly declared private here"
template <class T> concept C = sizeof(T) == 4;
template <class T> concept E = sizeof(T) == 8;

class S;

template <class T> struct O {
  template <class U> struct In { static int get(const S &s); };
  template <class U, class V> struct Pair {};
  template <class... U> struct P {};
  template <int N> struct Y {};
  template <T N> struct DY {};
  template <template <class> class F> struct Z {};
  template <C U> struct CIn {};
  template <class U> requires C<U> struct RIn {};
  struct Plain {};
  struct Mid {
    template <class U> struct In { static int get(const S &s); };
  };
};

template <class T> struct O<T *> {
  template <int N> struct In {};
};

class S {
  // Kind mismatch.
  template <class T> template <int U> friend struct O<T>::In;
  // Arity mismatch (too many / too few).
  template <class T> template <class U, class V> friend struct O<T>::In;
  template <class T> template <class U> friend struct O<T>::Pair;
  // Pack vs non-pack (both directions).
  template <class T> template <class... U> friend struct O<T>::In;
  template <class T> template <class U> friend struct O<T>::P;
  // Non-type parameter type mismatch (concrete and dependent).
  template <class T> template <long N> friend struct O<T>::Y;
  template <class T> template <int N> friend struct O<T>::DY;
  template <class T> template <T N> friend struct O<T>::Y;
  // Template template parameter head mismatch.
  template <class T> template <template <int> class F> friend struct O<T>::Z;
  // Type-constraint mismatch (extra, missing, different concept).
  template <class T> template <C U> friend struct O<T>::In;
  template <class T> template <class U> friend struct O<T>::CIn;
  template <class T> template <E U> friend struct O<T>::CIn;
  // Requires-clause mismatch (extra, missing, functionally equivalent type-constraint).
  template <class T> template <class U> requires C<U> friend struct O<T>::In;
  template <class T> template <class U> friend struct O<T>::RIn;
  template <class T> template <C U> friend struct O<T>::RIn;
  // Inner head naming a non-template member class.
  template <class T> template <class U> friend struct O<T>::Plain;
  // Partial specialization mismatch.
  template <class T> template <class U> friend struct O<T *>::In;
  // Nested class path mismatch.
  template <class T> template <int U> friend struct O<T>::Mid::In;
  int x = 1;
};

template <class T> template <class U> int O<T>::In<U>::get(const S &s) { return s.x; }
template <class T> template <class U> int O<T>::Mid::In<U>::get(const S &s) { return s.x; }
int use(const S &s) { return O<int>::In<char>::get(s) + O<int>::Mid::In<char>::get(s); }
