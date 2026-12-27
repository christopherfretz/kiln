//@ expect: compile-fail
//@ std: c++20
//@ diag: 21:24 error "no matching constructor for initialization of 'N'"
//@ diag: 16:21 note "in instantiation of static data member 'M::m<N>' requested here"
//@ diag: 14:20 note "candidate constructor not viable: requires 1 argument, but 0 were provided"
//@ diag: 14:8 note "candidate constructor (the implicit copy constructor) not viable: requires 1 argument, but 0 were provided"
//@ diag: 14:8 note "candidate constructor (the implicit move constructor) not viable: requires 1 argument, but 0 were provided"
//@ diag: 22:30 error "default initialization of an object of const type 'const double'"
//@ diag: 17:24 note "in instantiation of static data member 'M::c<double>' requested here"
// WP-5674: [temp.inst]/7: the definition of a specialization used before it
// is instantiated at the end of the unit, so a type that cannot be
// default-initialized is an error, at the definition. `size` only names its
// specialization.
struct N { int id; N(int); };
struct M { template<class T> static T m; template<class T> static const T c; };
int a() { return M::m<N>.id; }
double b() { return M::c<double>; }
struct O { O(int); };
unsigned long size = sizeof(M::m<O>);
// Later definitions.
template<class T> T M::m;
template<class T> const T M::c;
