// [class.protected] The type named in the protected access explanation (WP-4578).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ requires: clang<22
//@ diag: 20:40 error "'state' is a protected member of 'N::Base'"
//@ diag: 18:30 note "can only access this member on an object of type 'N::Concrete'"
//@ diag: 21:44 error "'state' is a protected member of 'N::Base'"
//@ diag: 18:30 note "must name member using the type of the current context 'N::Concrete'"
//@ diag: 24:40 error "'state' is a protected member of 'N::Base'"
//@ diag: 18:30 note "can only access this member on an object of type 'Pattern<T>'"
//@ diag: 25:44 error "'state' is a protected member of 'N::Base'"
//@ diag: 18:30 note "must name member using the type of the current context 'Pattern<T>'"
//@ diag: 28:40 error "'state' is a protected member of 'N::Base'"
//@ diag: 18:30 note "can only access this member on an object of type 'Pattern<type-parameter-0-0 *>'"

namespace N {
struct Base { protected: int state; };
struct Concrete : Base {
  void wrong_object(Base &base) { base.state = 1; }
  void wrong_qualifier() { auto p = &Base::state; }
};
template<class T> struct Pattern : Base {
  void wrong_object(Base &base) { base.state = 1; }
  void wrong_qualifier() { auto p = &Base::state; }
};
template<class T> struct Pattern<T*> : Base {
  void wrong_object(Base &base) { base.state = 1; }
};
}
