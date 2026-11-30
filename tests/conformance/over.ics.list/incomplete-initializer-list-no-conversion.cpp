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
namespace std { template <class> class initializer_list; }
struct B { B(std::initializer_list<int>); };
B b{1, 2};
B c = {1};
void f(std::initializer_list<int>);
void g() { f({1, 2}); }
std::initializer_list<int> il = {1, 2};
auto a = {1, 2};
