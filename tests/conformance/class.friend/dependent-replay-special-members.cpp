// [class.access]/6, [temp.friend]/1: a class befriends one specialization of a
// member function template. The constructors and destructors the template's
// body selects are checked in each instantiation too, also in an expression it
// shares with its instantiations (a cast, a temporary, a new-expression, an
// argument): `f<int>` is a friend, `f<long>` is not (WP-6009). In a
// requires-expression the check decides its value.
//@ std: c++20
//@ expect: compile-fail
//@ diag: 41:9 error "calling a private constructor of class 'C'"
//@ diag: 57:29 note "in instantiation of function template specialization 'M::ctor<long>' requested here"
//@ diag: 29:3 note "implicitly declared private here"
//@ diag: 43:9 error "calling a private constructor of class 'C'"
//@ diag: 44:13 error "calling a private constructor of class 'C'"
//@ diag: 45:8 error "calling a private constructor of class 'C'"
//@ diag: 46:5 error "calling a private constructor of class 'C'"
//@ diag: 47:17 error "calling a private constructor of class 'C'"
//@ diag: 42:9 error "calling a private constructor of class 'C'"
//@ diag: 50:9 error "temporary of type 'D' has private destructor"
//@ diag: 57:42 note "in instantiation of function template specialization 'M::dtor<long>' requested here"
//@ diag: 34:3 note "implicitly declared private here"
//@ diag: 51:5 error "variable of type 'D' has private destructor"
//@ diag: 53:21 error "'~D' is a private member of 'D'"
struct M {
  template<class U> int ctor(U);
  template<class U> int dtor(U);
  template<class U> bool req(U);
};
class C {
  C(int);
  friend int M::ctor<int>(int);
  friend bool M::req<int>(int);
};
class D {
  ~D();
  friend int M::dtor<int>(int);
public:
  D();
};
void take(const C&);
template<class U> int M::ctor(U) {
  (void)C(1);
  (void)C{1};
  (void)static_cast<C>(1);
  (void)new C(1);
  take(1);
  C c(1);
  return sizeof(C(1));
}
template<class U> int M::dtor(U) {
  (void)D();
  D d;
  D *q = nullptr;
  return sizeof((q->~D(), 0));
}
template<class U> bool M::req(U) { return requires { C(1); }; }
int befriended(M& m) { return m.ctor(1) + m.dtor(1) + m.req(1); }
int others(M& m) { return m.ctor(1L) + m.dtor(1L) + m.req(1L); }
