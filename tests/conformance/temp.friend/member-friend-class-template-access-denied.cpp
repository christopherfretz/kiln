// [temp.friend]/5, [temp.over.link]/6-7: access-time inner-head checking for
// [temp.friend]/5 member friend class templates when the target template is
// forward-declared at the friend declaration (or the qualifier does not name a
// pattern, e.g. `O<T*>` with no partial specialization). Every mismatching
// inner head (kind, arity, pack, NTTP type, TTP head, type-constraint,
// requires-clause, missing inner head, extra inner head, dependent NTTP/
// constraint mismatch on `O<long>`) is denied access, while matching friends
// (`Ok`, `O<int>::DY<1>`, `O<int>::ConD<int>`) succeed.
//@ skip(clang): clang rejects forward-declared [temp.friend]/5 class template friends and ignores O<T*>
//@ expect: compile-fail
//@ strict-diags
//@ diag: 70:59 warning "for friend class declaration is not supported; turning off access control for 'S'"
//@ diag: 71:70 warning "for friend class declaration is not supported; turning off access control for 'S'"
//@ diag: 72:64 warning "for friend class declaration is not supported; turning off access control for 'S'"
//@ diag: 73:61 warning "for friend class declaration is not supported; turning off access control for 'S'"
//@ diag: 74:60 warning "for friend class declaration is not supported; turning off access control for 'S'"
//@ diag: 75:76 warning "for friend class declaration is not supported; turning off access control for 'S'"
//@ diag: 76:57 warning "for friend class declaration is not supported; turning off access control for 'S'"
//@ diag: 77:75 warning "for friend class declaration is not supported; turning off access control for 'S'"
//@ diag: 78:42 warning "for friend class declaration is not supported; turning off access control for 'S'"
//@ diag: 79:61 warning "for friend class declaration is not supported; turning off access control for 'S'"
//@ diag: 80:59 warning "for friend class declaration is not supported; turning off access control for 'S'"
//@ diag: 81:65 warning "for friend class declaration is not supported; turning off access control for 'S'"
//@ diag: 82:61 warning "for friend class declaration is not supported; turning off access control for 'S'"
//@ diag: 83:61 warning "for friend class declaration is not supported; turning off access control for 'S'"
//@ diag: 112:87 error "'x' is a private member of 'S'"
//@ diag: 84:7 note "implicitly declared private here"
//@ diag: 113:64 error "'x' is a private member of 'S'"
//@ diag: 84:7 note "implicitly declared private here"
//@ diag: 104:85 error "'x' is a private member of 'S'"
//@ diag: 121:30 note "in instantiation of member function 'O<int>::Kind<char>::get' requested here"
//@ diag: 84:7 note "implicitly declared private here"
//@ diag: 105:86 error "'x' is a private member of 'S'"
//@ diag: 121:60 note "in instantiation of member function 'O<int>::Arity<char>::get' requested here"
//@ diag: 84:7 note "implicitly declared private here"
//@ diag: 106:85 error "'x' is a private member of 'S'"
//@ diag: 122:30 note "in instantiation of member function 'O<int>::Pack<char>::get' requested here"
//@ diag: 84:7 note "implicitly declared private here"
//@ diag: 107:93 error "'x' is a private member of 'S'"
//@ diag: 122:61 note "in instantiation of member function 'O<int>::Unpack<char>::get' requested here"
//@ diag: 84:7 note "implicitly declared private here"
//@ diag: 108:83 error "'x' is a private member of 'S'"
//@ diag: 123:27 note "in instantiation of member function 'O<int>::Nttp<1>::get' requested here"
//@ diag: 84:7 note "implicitly declared private here"
//@ diag: 109:101 error "'x' is a private member of 'S'"
//@ diag: 123:54 note "in instantiation of member function 'O<int>::Ttp<Box>::get' requested here"
//@ diag: 84:7 note "implicitly declared private here"
//@ diag: 110:85 error "'x' is a private member of 'S'"
//@ diag: 124:29 note "in instantiation of member function 'O<int>::TCon<int>::get' requested here"
//@ diag: 84:7 note "implicitly declared private here"
//@ diag: 111:84 error "'x' is a private member of 'S'"
//@ diag: 124:56 note "in instantiation of member function 'O<int>::Req<int>::get' requested here"
//@ diag: 84:7 note "implicitly declared private here"
//@ diag: 114:79 error "'x' is a private member of 'S'"
//@ diag: 126:27 note "in instantiation of member function 'O<long>::DY<1>::get' requested here"
//@ diag: 84:7 note "implicitly declared private here"
//@ diag: 115:87 error "'x' is a private member of 'S'"
//@ diag: 126:57 note "in instantiation of member function 'O<long>::ConD<long>::get' requested here"
//@ diag: 84:7 note "implicitly declared private here"
//@ diag: 116:86 error "'x' is a private member of 'S'"
//@ diag: 127:33 note "in instantiation of member function 'O<int *>::PtrIn<char>::get' requested here"
//@ diag: 84:7 note "implicitly declared private here"
template <class T> concept C = sizeof(T) == 4;
template <class A, class B> concept Same = __is_same(A, B);
template <class> struct Box {};

template <class T> struct O;

class S {
  template <class T> template <int U> friend struct O<T>::Kind;
  template <class T> template <class U, class V> friend struct O<T>::Arity;
  template <class T> template <class... U> friend struct O<T>::Pack;
  template <class T> template <class U> friend struct O<T>::Unpack;
  template <class T> template <long N> friend struct O<T>::Nttp;
  template <class T> template <template <int> class F> friend struct O<T>::Ttp;
  template <class T> template <C U> friend struct O<T>::TCon;
  template <class T> template <class U> requires C<U> friend struct O<T>::Req;
  template <class T> friend struct O<T>::NoHead;
  template <class T> template <class U> friend struct O<T>::Plain;
  template <class T> template <int N> friend struct O<T>::DY;
  template <class T> template <Same<int> U> friend struct O<T>::ConD;
  template <class T> template <int U> friend struct O<T *>::PtrIn;
  template <class T> template <class U> friend struct O<T>::Ok;
  int x = 1;
};

template <class T> struct O {
  template <class U> struct Kind { static int get(const S &s); };
  template <class U> struct Arity { static int get(const S &s); };
  template <class U> struct Pack { static int get(const S &s); };
  template <class... U> struct Unpack { static int get(const S &s); };
  template <int N> struct Nttp { static int get(const S &s); };
  template <template <class> class F> struct Ttp { static int get(const S &s); };
  template <class U> struct TCon { static int get(const S &s); };
  template <class U> struct Req { static int get(const S &s); };
  template <class U> struct NoHead { static int get(const S &s); };
  struct Plain { static int get(const S &s); };
  template <T N> struct DY { static int get(const S &s); };
  template <Same<T> U> struct ConD { static int get(const S &s); };
  template <class U> struct PtrIn { static int get(const S &s); };
  template <class U> struct Ok { static int get(const S &s); };
};

template <class T> template <class U> int O<T>::Kind<U>::get(const S &s) { return s.x; }
template <class T> template <class U> int O<T>::Arity<U>::get(const S &s) { return s.x; }
template <class T> template <class U> int O<T>::Pack<U>::get(const S &s) { return s.x; }
template <class T> template <class... U> int O<T>::Unpack<U...>::get(const S &s) { return s.x; }
template <class T> template <int N> int O<T>::Nttp<N>::get(const S &s) { return s.x; }
template <class T> template <template <class> class F> int O<T>::Ttp<F>::get(const S &s) { return s.x; }
template <class T> template <class U> int O<T>::TCon<U>::get(const S &s) { return s.x; }
template <class T> template <class U> int O<T>::Req<U>::get(const S &s) { return s.x; }
template <class T> template <class U> int O<T>::NoHead<U>::get(const S &s) { return s.x; }
template <class T> int O<T>::Plain::get(const S &s) { return s.x; }
template <class T> template <T N> int O<T>::DY<N>::get(const S &s) { return s.x; }
template <class T> template <Same<T> U> int O<T>::ConD<U>::get(const S &s) { return s.x; }
template <class T> template <class U> int O<T>::PtrIn<U>::get(const S &s) { return s.x; }
template <class T> template <class U> int O<T>::Ok<U>::get(const S &s) { return s.x; }

int main() {
  S s;
  return O<int>::Kind<char>::get(s) + O<int>::Arity<char>::get(s) +
         O<int>::Pack<char>::get(s) + O<int>::Unpack<char>::get(s) +
         O<int>::Nttp<1>::get(s) + O<int>::Ttp<Box>::get(s) +
         O<int>::TCon<int>::get(s) + O<int>::Req<int>::get(s) +
         O<int>::NoHead<char>::get(s) + O<int>::Plain::get(s) +
         O<long>::DY<1L>::get(s) + O<long>::ConD<long>::get(s) +
         O<int *>::PtrIn<char>::get(s) +
         // Valid controls that MUST be granted access (no error):
         O<int>::DY<1>::get(s) + O<int>::ConD<int>::get(s) + O<int>::Ok<char>::get(s);
}
