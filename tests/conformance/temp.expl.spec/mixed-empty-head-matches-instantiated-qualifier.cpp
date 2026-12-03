// [temp.expl.spec]/17: the first empty head matches L1<char>, so the
// following non-empty head cannot match L2<short>. An ordinary variable
// has no specialization head of its own.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 15:12 error "template parameter list matching the non-templated nested type 'L1<char>::L2<short>' should be empty ('template<>')"
//@ diag: 18:12 error "extraneous 'template<>' in declaration of variable 'n'"
//@ diag: 22:1 error "extraneous 'template<>' in declaration of variable 'n'"

template<class A> struct L1 {
  template<class B> struct L2 {
    template<class C> struct L3 {};
  };
};
template<> template<class C> struct L1<char>::L2<short>::L3<C*> {};

template<class T> struct O { static int n; };
template<> template<> int O<long>::n = 2;
int x = O<long>::n;

template<> struct O<char> { static int n; };
template<> int O<char>::n = 3;
int y = O<char>::n;
