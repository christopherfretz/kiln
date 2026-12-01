// [over.ics.list]/1, /5, [basic.types.general]/5: a braced-init-list
// converts to a class only when the class is complete, so an undefined
// `std::initializer_list<int>` is no conversion (clang's
// `TryListConversion` checks completeness first): the initializer-list
// constructor is not viable, and no "layout not recognized" error is
// reported for the undefined class. Initializing the class itself needs
// its definition. Reduced from GCC g++.dg/cpp0x/initlist100.C. WP-3846.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ diag: 27:3 error "no matching constructor for initialization of 'B'"
//@ diag: 26:12 note "candidate constructor not viable: requires 1 argument, but 2 were provided"
//@ diag: 26:8 note "candidate constructor (the implicit copy constructor) not viable: requires 1 argument, but 2 were provided"
//@ diag: 26:8 note "candidate constructor (the implicit move constructor) not viable: requires 1 argument, but 2 were provided"
//@ diag: 28:3 error "no matching constructor for initialization of 'B'"
//@ diag: 26:8 note "candidate constructor (the implicit copy constructor) not viable: no known conversion from 'int' to 'const B' for 1st argument"
//@ diag: 26:8 note "candidate constructor (the implicit move constructor) not viable: no known conversion from 'int' to 'B' for 1st argument"
//@ diag: 26:12 note "candidate constructor not viable: no known conversion from 'int' to 'std::initializer_list<int>' for 1st argument"
//@ diag: 30:12 error "no matching function for call to 'f'"
//@ diag: 29:6 note "candidate function not viable: cannot convert initializer list argument to 'std::initializer_list<int>'"
//@ diag: 31:28 error "implicit instantiation of undefined template 'std::initializer_list<int>'"
//@ diag: 25:40 note "template is declared here"
//@ diag: 32:6 error "implicit instantiation of undefined template 'std::initializer_list<int>'"
//@ diag: 25:40 note "template is declared here"
namespace std { template <class> class initializer_list; }
struct B { B(std::initializer_list<int>); };
B b{1, 2};
B c = {1};
void f(std::initializer_list<int>);
void g() { f({1, 2}); }
std::initializer_list<int> il = {1, 2};
auto a = {1, 2};
