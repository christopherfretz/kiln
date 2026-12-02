//@ expect: compile-ok
//@ strict-diags
//@ diag: 9:23 warning "zero"
//@ diag: 7:45 note "from 'diagnose_if' attribute on 'g<int>'"
// [temp.expl.spec]/7 (WP-3996): the matched attribute's parameter can
// have a different name from the explicit specialization's parameter.
template<class T> int g(T x) __attribute__((diagnose_if(x == 0, "zero", "warning"))) { return x; }
template<> int g<int>(int value) { return value + 1; }
int use() { return g(0); }
