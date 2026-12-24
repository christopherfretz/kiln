// [class.access]/6, [temp.friend]/1: a class befriends one specialization of a
// member function template. The constructors and destructors the template's
// body selects are checked in each instantiation too, also in an expression it
// shares with its instantiations (a cast, a temporary, a new-expression, an
// argument): `f<int>` is a friend, `f<long>` is not (WP-6009). In a
// requires-expression the check decides its value.
//@ std: c++20
//@ expect: compile-fail
//@ diag: 45:9 error "calling a private constructor of class 'C'"
//@ diag: 64:29 note "in instantiation of function template specialization 'M::ctor<long>' requested here"
//@ diag: 31:3 note "implicitly declared private here"
//@ diag: 47:9 error "calling a private constructor of class 'C'"
//@ diag: 48:13 error "calling a private constructor of class 'C'"
//@ diag: 49:8 error "calling a private constructor of class 'C'"
//@ diag: 50:17 error "calling a private constructor of class 'C'"
//@ diag: 46:9 error "calling a private constructor of class 'C'"
//@ diag: 53:9 error "temporary of type 'D' has private destructor"
//@ diag: 64:42 note "in instantiation of function template specialization 'M::dtor<long>' requested here"
//@ diag: 37:3 note "implicitly declared private here"
//@ diag: 57:5 error "calling a private constructor of class 'C'"
//@ diag: 64:55 note "in instantiation of function template specialization 'M::vars<long>' requested here"
//@ diag: 58:5 error "variable of type 'D' has private destructor"
//@ diag: 60:21 error "'~D' is a private member of 'D'"
struct M {
  template<class U> int ctor(U);
  template<class U> int dtor(U);
  template<class U> int vars(U);
  template<class U> bool req(U);
};
class C {
  C(int);
  friend int M::ctor<int>(int);
  friend int M::vars<int>(int);
  friend bool M::req<int>(int);
};
class D {
  ~D();
  friend int M::dtor<int>(int);
  friend int M::vars<int>(int);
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
  return sizeof(C(1));
}
template<class U> int M::dtor(U) {
  (void)D();
  return 0;
}
template<class U> int M::vars(U) {
  C c(1);
  D d;
  D *q = nullptr;
  return sizeof((q->~D(), 0));
}
template<class U> bool M::req(U) { return requires { C(1); }; }
int befriended(M& m) { return m.ctor(1) + m.dtor(1) + m.vars(1) + m.req(1); }
int others(M& m) { return m.ctor(1L) + m.dtor(1L) + m.vars(1L) + m.req(1L); }
