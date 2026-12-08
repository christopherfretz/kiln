// [temp.dep.type]/1-2, [temp.res.general], [namespace.udecl]/1,
// [temp.variadic]/5: negative controls for out-of-line member definitions
// referencing a dependent `using typename` member of the current instantiation:
// - genuinely different member name (`Box<T>::Other`),
// - dependent base qualifier (`typename T::In`) instead of `In`/`Box<T>::In`,
// - unrelated class template (`Other<T>::In`),
// - different specialization of the same template (`Box<U>::In`),
// - base template that is not the current instantiation (`Box<T>::In` for `Sub<T>`),
// - in-class redeclaration `void f(In); void f(typename Box<T>::In);`,
// - static data member type mismatch,
// - pack-expanded member mismatch and empty-pack instantiation error.
// clang 19 spelling; the -clang22 sibling has clang 22's `Box defined here` notes.
//@ expect: compile-fail
//@ strict-diags
//@ requires: clang<22
//@ std: c++20
//@ diag: 41:8 error "class member cannot be redeclared"
//@ diag: 40:8 note "previous declaration is here"
//@ diag: 50:51 error "return type of out-of-line definition of 'Box::g' differs from that in the declaration"
//@ diag: 42:6 note "previous declaration is here"
//@ diag: 51:43 error "return type of out-of-line definition of 'Box::g2' differs from that in the declaration"
//@ diag: 43:6 note "previous declaration is here"
//@ diag: 52:48 error "out-of-line definition of 'g3' does not match any declaration in 'Box<T>'"
//@ diag: 53:50 error "return type of out-of-line definition of 'Box::g4' differs from that in the declaration"
//@ diag: 45:6 note "previous declaration is here"
//@ diag: 55:29 error "out-of-line definition of 'h' does not match any declaration in 'Box<T>'"
//@ diag: 56:51 error "redefinition of 's' with a different type: 'typename Box<T>::Other' vs 'In'"
//@ diag: 47:13 note "previous declaration is here"
//@ diag: 62:48 error "return type of out-of-line definition of 'Sub::g' differs from that in the declaration"
//@ diag: 60:6 note "previous declaration is here"
//@ diag: 68:65 error "return type of out-of-line definition of 'PBox::g' differs from that in the declaration"
//@ diag: 66:6 note "previous declaration is here"
//@ diag: 72:3 error "member using declaration 'In' instantiates to an empty pack"
//@ diag: 76:12 note "in instantiation of template class 'EmptyBox<>' requested here"

template <class T> struct Other { struct In {}; };

template <class T> struct Box : T {
  using typename T::In;
  void f(In);
  void f(typename Box<T>::In);
  In g(In);
  In g2(In);
  In g3(In);
  In g4(In);
  template <class U> In h(U);
  static In s;
};

template <class T> typename Box<T>::Other Box<T>::g(In a) { return a; }
template <class T> typename T::In Box<T>::g2(In a) { return a; }
template <class T> typename Box<T>::In Box<T>::g3(typename T::In a) { return a; }
template <class T> typename Other<T>::In Box<T>::g4(In a) { return a; }
template <class T> template <class U>
typename Box<U>::In Box<T>::h(U) { return {}; }
template <class T> typename Box<T>::Other Box<T>::s{};

template <class T> struct Sub : Box<T> {
  using typename Box<T>::In;
  In g(In);
};
template <class T> typename Box<T>::In Sub<T>::g(In a) { return a; }

template <class... Ts> struct PBox : Ts... {
  using typename Ts::In...;
  In g(In);
};
template <class... Ts> typename PBox<Ts...>::Other PBox<Ts...>::g(In a) { return a; }

template <class... Ts> struct EmptyBox : Ts... {
  using typename Ts::In...;
  In g(In);
};
template <class... Ts>
typename EmptyBox<Ts...>::In EmptyBox<Ts...>::g(In a) { return a; }
EmptyBox<> empty_box;
