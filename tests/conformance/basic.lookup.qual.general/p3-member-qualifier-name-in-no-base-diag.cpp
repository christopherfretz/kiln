// [basic.lookup.qual.general]/1-2, [temp.dep.type]/5.4: `A` of `this->A::m()`, a member
// of an unknown specialization, is looked up in the class of the instantiation and
// only there. What is not a type of that class is an error in the instantiation, with
// the texts of clang 19 and 22 (WP-5817); g++ 13, 14 and 16.1 reject the same lines.
//@ expect: compile-fail
//@ diag: 33 error "use of undeclared identifier 'A'"
//@ diag: 35 error "'A' is not a class, namespace, or enumeration"
//@ diag: 37 error "'A' is not a class, namespace, or enumeration"
//@ diag: 39 error "' (aka 'int') is not a class, namespace, or enumeration"
//@ diag: 41 error "no member named 'm' in 'Enumeration::A'"
//@ diag: 43 error "no member named 'm' in 'NoMember::A'"
//@ diag: 45 error "'Z::m' is not a member of class 'C7<NotABase>'"
//@ diag: 47 error "member 'A' found in multiple base classes of different types"
//@ diag: 49 error "'A' is a private member of 'Private'"
//@ diag: 51 error "no member named 'Zq' in 'S1'"
//@ diag: 53 error "use of undeclared identifier 'A'"
//@ diag: 55 error "use of undeclared identifier 'A'"
struct B2 { int m(); };
struct Z { int m(); };

struct Nothing : B2 {};
struct Data : B2 { int A; };
struct Function : B2 { int A(); };
struct Integer : B2 { typedef int A; };
struct Enumeration : B2 { enum A { e }; };
struct NoMember : B2 { struct A {}; };
struct NotABase : B2 { using A = Z; };
struct S1 { using A = B2; };
struct S2 { using A = Z; };
struct Ambiguous : S1, S2, B2 {};
class Private : public B2 { using A = B2; };

template <class T> struct C1 : T { int f() { return this->A::m(); } };
int a = C1<Nothing>().f();
template <class T> struct C2 : T { int f() { return this->A::m(); } };
int b = C2<Data>().f();
template <class T> struct C3 : T { int f(C3 *p) { return p->A::m(); } };
int c = C3<Function>().f(0);
template <class T> struct C4 : T { int f(C4 &o) { return o.A::m(); } };
int d(C4<Integer> &o) { return o.f(o); }
template <class T> struct C5 : T { int f() { return this->A::m(); } };
int e = C5<Enumeration>().f();
template <class T> struct C6 : T { int f() { return this->A::m(); } };
int f = C6<NoMember>().f();
template <class T> struct C7 : T { int f() { return this->A::m(); } };
int g = C7<NotABase>().f();
template <class T> struct C8 : T { int f() { return this->A::m(); } };
int h = C8<Ambiguous>().f();
template <class T> struct C9 : T { int f() { return this->A::m(); } };
int i = C9<Private>().f();
template <class T> struct C10 : T { int f() { return this->S1::Zq::m(); } };
int j = C10<Ambiguous>().f();
template <class T> struct Arrow : T { Arrow *operator->(); int f(Arrow &c) { return c->A::m(); } };
int k(Arrow<Nothing> &c) { return c.f(c); }
template <class T> struct Array : T { int f() { Array c[1]; return c->A::m(); } };
int l = Array<Nothing>().f();
