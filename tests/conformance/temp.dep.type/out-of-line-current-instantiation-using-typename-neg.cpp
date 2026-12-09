// [temp.dep.type]/1-2, [temp.res.general], [namespace.udecl]/1,
// [temp.variadic]/5: negative controls for out-of-line member definitions
// referencing a dependent `using typename` member of the current instantiation:
// - genuinely different member name (`Box<T>::Other`),
// - different `using typename` member (`Box<T>::Out`, `Box<T>::Out::Sub`,
//   `Box<T>::Out::template Rebind<U>`),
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
//@ diag: 49:8 error "class member cannot be redeclared"
//@ diag: 48:8 note "previous declaration is here"
//@ diag: 61:51 error "return type of out-of-line definition of 'Box::g' differs from that in the declaration"
//@ diag: 50:6 note "previous declaration is here"
//@ diag: 62:43 error "return type of out-of-line definition of 'Box::g2' differs from that in the declaration"
//@ diag: 51:6 note "previous declaration is here"
//@ diag: 63:48 error "out-of-line definition of 'g3' does not match any declaration in 'Box<T>'"
//@ diag: 64:50 error "return type of out-of-line definition of 'Box::g4' differs from that in the declaration"
//@ diag: 53:6 note "previous declaration is here"
//@ diag: 65:49 error "return type of out-of-line definition of 'Box::g5' differs from that in the declaration"
//@ diag: 54:6 note "previous declaration is here"
//@ diag: 66:54 error "return type of out-of-line definition of 'Box::g6' differs from that in the declaration"
//@ diag: 55:20 note "previous declaration is here"
//@ diag: 68:29 error "out-of-line definition of 'h' does not match any declaration in 'Box<T>'"
//@ diag: 70:50 error "out-of-line definition of 'h2' does not match any declaration in 'Box<T>'"
//@ diag: 71:51 error "redefinition of 's' with a different type: 'typename Box<T>::Other' vs 'In'"
//@ diag: 58:13 note "previous declaration is here"
//@ diag: 77:48 error "return type of out-of-line definition of 'Sub::g' differs from that in the declaration"
//@ diag: 75:6 note "previous declaration is here"
//@ diag: 83:65 error "return type of out-of-line definition of 'PBox::g' differs from that in the declaration"
//@ diag: 81:6 note "previous declaration is here"
//@ diag: 87:3 error "member using declaration 'In' instantiates to an empty pack"
//@ diag: 91:12 note "in instantiation of template class 'EmptyBox<>' requested here"

template <class T> struct Other { struct In {}; };

template <class T> struct Box : T {
  using typename T::In;
  using typename T::Out;
  void f(In);
  void f(typename Box<T>::In);
  In g(In);
  In g2(In);
  In g3(In);
  In g4(In);
  In g5(In);
  typename In::Sub g6(In);
  template <class U> In h(U);
  template <class U> typename In::template Rebind<U> h2(In);
  static In s;
};

template <class T> typename Box<T>::Other Box<T>::g(In a) { return a; }
template <class T> typename T::In Box<T>::g2(In a) { return a; }
template <class T> typename Box<T>::In Box<T>::g3(typename T::In a) { return a; }
template <class T> typename Other<T>::In Box<T>::g4(In a) { return a; }
template <class T> typename Box<T>::Out Box<T>::g5(In a) { return a; }
template <class T> typename Box<T>::Out::Sub Box<T>::g6(In a) { return a; }
template <class T> template <class U>
typename Box<U>::In Box<T>::h(U) { return {}; }
template <class T> template <class U>
typename Box<T>::Out::template Rebind<U> Box<T>::h2(In a) { return a; }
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
