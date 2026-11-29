// [temp.friend]/5, [temp.over.link]/6, [dcl.type.elab]/5: member friend class
// template head/kind mismatches where clang diverges (clang accepts or ignores
// with -Wunsupported-friend):
// - No inner head naming a member class template (`template<class T> friend
//   struct O<T>::In;`): clang emits -Wunsupported-friend and turns off access
//   control; kiln and GCC reject it and deny access.
// - Swapped dependent requires-clause (`Same<U, T>` vs `Same<T, U>`): clang 22
//   accepts; clang 19 and kiln reject it and deny access.
// - Inside a class template `S<W>`: uninstantiated mismatches are not diagnosed;
//   instantiated mismatches (kind, dependent NTTP type, dependent type-
//   constraint, inner head naming non-template `Plain`) are diagnosed at
//   instantiation and grant no access (clang ignores with -Wunsupported-friend;
//   GCC diagnoses at instantiation).
//@ skip(clang): clang accepts or ignores these [temp.friend]/5 member class template mismatches
//@ expect: compile-fail
//@ strict-diags
//@ diag: 64:42 error "template 'In' cannot be referenced with the 'struct' specifier"
//@ diag: 52:29 note "declared here"
//@ diag: 66:50 error "requires clause differs in template redeclaration"
//@ diag: 56:31 note "previous template declaration is here"
//@ diag: 77:36 error "template parameter has a different kind in template redeclaration"
//@ diag: 93:11 note "in instantiation of template class 'SBad<int>' requested here"
//@ diag: 52:19 note "previous template declaration is here"
//@ diag: 82:34 error "template non-type parameter has a different type 'long' in template redeclaration"
//@ diag: 95:12 note "in instantiation of template class 'SDep<long>' requested here"
//@ diag: 57:17 note "previous non-type template parameter with type 'int' is here"
//@ diag: 86:32 error "type constraint differs in template redeclaration"
//@ diag: 97:15 note "in instantiation of template class 'SDepCon<long>' requested here"
//@ diag: 58:13 note "previous template declaration is here"
//@ diag: 90:61 error "redefinition of 'Plain' as different kind of symbol"
//@ diag: 98:13 note "in instantiation of template class 'SPlain<int>' requested here"
//@ diag: 59:10 note "previous definition is here"
//@ diag: 72:59 warning "for friend class declaration is not supported; turning off access control for 'Uninst'"
//@ diag: 73:57 warning "for friend class declaration is not supported; turning off access control for 'Uninst'"
//@ diag: 77:59 warning "for friend class declaration is not supported; turning off access control for 'SBad'"
//@ diag: 82:57 warning "for friend class declaration is not supported; turning off access control for 'SDep'"
//@ diag: 86:63 warning "for friend class declaration is not supported; turning off access control for 'SDepCon'"
//@ diag: 90:61 warning "for friend class declaration is not supported; turning off access control for 'SPlain'"
//@ diag: 100:83 error "'x' is a private member of 'S'"
//@ diag: 67:7 note "implicitly declared private here"
//@ diag: 101:105 error "'x' is a private member of 'S'"
//@ diag: 67:7 note "implicitly declared private here"
//@ diag: 102:93 error "'x' is a private member of 'SBad<int>'"
//@ diag: 105:83 note "in instantiation of member function 'O<int>::In<char>::get_bad' requested here"
//@ diag: 78:7 note "implicitly declared private here"
template <class A, class B> concept Same = __is_same(A, B);

class S;
template <class W> class SBad;

template <class T> struct O {
  template <class U> struct In {
    static int get(const S &s);
    static int get_bad(const SBad<T> &s);
  };
  template <class U> requires Same<T, U> struct ReqD { static int get(const S &s); };
  template <int N> struct Y {};
  template <Same<int> U> struct Q {};
  struct Plain {};
};

class S {
  // Missing inner head naming a member class template.
  template <class T> friend struct O<T>::In;
  // Dependent requires-clause with swapped arguments.
  template <class T> template <class U> requires Same<U, T> friend struct O<T>::ReqD;
  int x = 1;
};

// Uninstantiated: must not diagnose head errors.
template <class W> struct Uninst {
  template <class T> template <int U> friend struct O<T>::In;
  template <class T> template <W N> friend struct O<T>::Y;
};

template <class W> class SBad {
  template <class T> template <int U> friend struct O<T>::In;
  int x = 2;
};

template <class W> class SDep {
  template <class T> template <W N> friend struct O<T>::Y;
};

template <class W> class SDepCon {
  template <class T> template <Same<W> U> friend struct O<T>::Q;
};

template <class W> class SPlain {
  template <class T> template <class U> friend struct O<T>::Plain;
};

SBad<int> sb;
SDep<int> sd_ok;
SDep<long> sd_bad;
SDepCon<int> sc_ok;
SDepCon<long> sc_bad;
SPlain<int> sp;

template <class T> template <class U> int O<T>::In<U>::get(const S &s) { return s.x; }
template <class T> template <class U> requires Same<T, U> int O<T>::ReqD<U>::get(const S &s) { return s.x; }
template <class T> template <class U> int O<T>::In<U>::get_bad(const SBad<T> &s) { return s.x; }

int use(const S &s, const SBad<int> &sb_ref) {
  return O<int>::In<char>::get(s) + O<int>::ReqD<int>::get(s) + O<int>::In<char>::get_bad(sb_ref);
}
