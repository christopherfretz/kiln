// [over.best.ics]/4, [dcl.init.list]/3.7: three braces around an element of
// the class need two user-defined conversions. They are refused in a template
// where they are written, as outside one, and two braces are not.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 15:41 error "no matching function for call to 'late'"
//@ diag: 14:5 note "candidate function not viable: cannot convert initializer list argument to 'const C'"
//@ diag: 16:59 error "no matching function for call to 'late'"
//@ diag: 14:5 note "candidate function not viable: cannot convert initializer list argument to 'const C'"
//@ diag: 17:51 error "no matching constructor for initialization of 'const C &'"
//@ diag: 13:12 note "candidate constructor not viable: cannot convert initializer list argument to 'int'"
//@ diag: 13:20 note "candidate constructor not viable: cannot convert initializer list argument to 'const C'"
struct C { C(int); C(const C &); };
int late(const C &);
int plain(C lv) { return late({{lv}}) + late({{{lv}}}); }
template <class P> int call(C lv) { return late({{lv}}) + late({{{lv}}}); }
template <class P> void variable(C lv) { const C &r = {{{lv}}}; }
template int call<int>(C);
template void variable<int>(C);
