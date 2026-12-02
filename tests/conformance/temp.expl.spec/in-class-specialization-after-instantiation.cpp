// [temp.expl.spec]/7: the enclosing class has
// already used its member class template specialization.
//@ expect: compile-fail
//@ diag: 9:21 error "explicit specialization of 'I<int>' after instantiation"
//@ diag: 8:10 note "implicit instantiation first required here"
template<class A> struct O {
  template<class T> struct I {};
  I<int> x;
  template<> struct I<int> {};
};
O<int> x;
