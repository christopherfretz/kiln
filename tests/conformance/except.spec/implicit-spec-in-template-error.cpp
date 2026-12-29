// [except.spec]/13: a template definition that names a function of a class
// template specialization in a non-dependent expression needs its exception
// specification, also when the template is never instantiated.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 12:35 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 16:12 note "in instantiation of exception specification for 'operator=' requested here"
//@ diag: 22:7 note "in evaluation of exception specification for 'W::operator=' needed here"
template <class U>
struct Bad {
  Bad &operator=(Bad &&) noexcept(U::nope);
  Bad();
};
struct W {
  Bad<int> b;
};
struct X {
  W w;
  template <class T>
  void g(T) {
    w = W();
  }
};
