// [temp.expl.spec]/17: three instantiated enclosing class templates
// need three empty heads. Report each missing head and keep the
// specialization available to its later uses.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 20:46 error "template specialization requires 'template<>'"
//@ diag: 20:46 error "template specialization requires 'template<>'"
//@ diag: 21:45 error "template specialization requires 'template<>'"
//@ diag: 21:45 error "template specialization requires 'template<>'"
//@ diag: 21:45 error "template specialization requires 'template<>'"

template<class A> struct L1 {
  template<class B> struct L2 {
    template<class C> struct L3 {
      static int n;
      static constexpr int f();
    };
  };
};
template<> int L1<char>::L2<short>::L3<int>::n = 2;
constexpr int L1<char>::L2<short>::L3<int>::f() { return 7; }
static_assert(L1<char>::L2<short>::L3<int>::f() == 7);
