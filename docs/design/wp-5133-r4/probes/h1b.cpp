template<int*> struct X {};
template<class T> int a15() { static union { int ua; float ub; }; X<&ua> x; return 0; }
int u15 = a15<int>();
