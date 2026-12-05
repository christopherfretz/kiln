// A member template's specialization keeps the distinct leading type
// occurrences from its in-class declaration and out-of-line definition.
//@ std: c++20
//@ written-refs: inst-member-template-specialized-leading.refs
//@ args: -fkiln-written-ref-keys

template<class A, class B, class C> struct P {};
template<class A, class B> struct P2 {};
struct Input { using Z = int; };
struct In2 { using Z = short; };

template<class T> struct C {
  template<class U> static P<typename U::Z, typename U::Z, typename U::Z> mt();
};
template<> template<class U>
P<typename U::Z, typename U::Z, typename U::Z> C<Input>::mt() { return {}; }
void u() { C<Input>::mt<In2>(); }

template<class T> struct E {
  template<class U> static P2<typename U::Z, typename U::Z> mt();
};
template<> template<class U>
P2<typename U::Z, typename U::Z> E<Input>::mt() { return {}; }
void u2() { E<Input>::mt<In2>(); }

template<class T> struct Outer {
  template<class U> struct In {
    template<class V> static P<typename V::Z, typename U::Z, typename V::Z> f();
  };
};
template<> template<> template<class V>
P<typename V::Z, short, typename V::Z> Outer<Input>::In<In2>::f() { return {}; }
void u3() { Outer<Input>::In<In2>::f<Input>(); }
