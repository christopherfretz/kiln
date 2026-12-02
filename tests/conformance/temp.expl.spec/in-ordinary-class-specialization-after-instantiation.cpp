// [temp.expl.spec]/7: an ordinary class's member template is
// qualified in the specialization-after-instantiation diagnostic.
//@ expect: compile-fail
//@ diag: 9:21 error "explicit specialization of 'S::I<int>' after instantiation"
//@ diag: 8:10 note "implicit instantiation first required here"
struct S {
  template<class T> struct I {};
  I<int> use;
  template<> struct I<int> {};
};
