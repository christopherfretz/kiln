// [temp.dep.type]/1-2, [temp.res.general], [namespace.udecl]/1,
// [temp.variadic]/5: negative controls for out-of-line member definitions
// referencing a dependent `using typename` member of the current instantiation
// (clang 22 sibling of out-of-line-current-instantiation-using-typename-neg.cpp).
//@ expect: compile-fail
//@ strict-diags
//@ requires: clang>=22
//@ std: c++20
//@ diag: 42:8 error "class member cannot be redeclared"
//@ diag: 41:8 note "previous declaration is here"
//@ diag: 54:51 error "return type of out-of-line definition of 'Box::g' differs from that in the declaration"
//@ diag: 43:6 note "previous declaration is here"
//@ diag: 55:43 error "return type of out-of-line definition of 'Box::g2' differs from that in the declaration"
//@ diag: 44:6 note "previous declaration is here"
//@ diag: 56:48 error "out-of-line definition of 'g3' does not match any declaration in 'Box<T>'"
//@ diag: 38:27 note "Box defined here"
//@ diag: 57:50 error "return type of out-of-line definition of 'Box::g4' differs from that in the declaration"
//@ diag: 46:6 note "previous declaration is here"
//@ diag: 58:49 error "return type of out-of-line definition of 'Box::g5' differs from that in the declaration"
//@ diag: 47:6 note "previous declaration is here"
//@ diag: 59:54 error "return type of out-of-line definition of 'Box::g6' differs from that in the declaration"
//@ diag: 48:20 note "previous declaration is here"
//@ diag: 61:29 error "out-of-line definition of 'h' does not match any declaration in 'Box<T>'"
//@ diag: 38:27 note "Box defined here"
//@ diag: 63:50 error "out-of-line definition of 'h2' does not match any declaration in 'Box<T>'"
//@ diag: 38:27 note "Box defined here"
//@ diag: 64:51 error "redefinition of 's' with a different type: 'typename Box<T>::Other' vs 'In'"
//@ diag: 51:13 note "previous declaration is here"
//@ diag: 70:48 error "return type of out-of-line definition of 'Sub::g' differs from that in the declaration"
//@ diag: 68:6 note "previous declaration is here"
//@ diag: 76:65 error "return type of out-of-line definition of 'PBox::g' differs from that in the declaration"
//@ diag: 74:6 note "previous declaration is here"
//@ diag: 80:3 error "member using declaration 'In' instantiates to an empty pack"
//@ diag: 84:12 note "in instantiation of template class 'EmptyBox<>' requested here"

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
