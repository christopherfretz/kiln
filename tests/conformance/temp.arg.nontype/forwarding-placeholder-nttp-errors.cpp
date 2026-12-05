// [temp.param]/6 and /7, [temp.arg.nontype]/1 and /4 (WP-4609).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 22:16 error "non-type template parameter has rvalue reference type 'int &&'"
//@ diag: 24:9 error "non-type template parameter has rvalue reference type 'int &&'"
//@ diag: 23:17 note "template parameter is declared here"
//@ diag: 25:9 error "non-type template parameter has rvalue reference type 'int &&'"
//@ diag: 23:17 note "template parameter is declared here"
//@ diag: 27:11 error "non-type template parameter has rvalue reference type 'const int &&'"
//@ diag: 26:23 note "template parameter is declared here"
//@ diag: 29:9 error "non-type template parameter has rvalue reference type 'int *&&'"
//@ diag: 28:18 note "template parameter is declared here"
//@ diag: 30:38 error "non-type template argument is not a constant expression"
//@ diag: 30:38 note "reference to 'automatic' is not a constant expression"
//@ diag: 30:19 note "declared here"
//@ diag: 35:9 error "type 'NonStructural' of non-type template parameter is not a structural type"
//@ diag: 32:36 note "'NonStructural' is not a structural type because it has a mutable non-static data member"
//@ diag: 34:15 note "template parameter is declared here"

int value;
template<int&& Ref> struct Fixed;
template<auto&& Ref> struct Forward {};
Forward<1> r;
Forward<static_cast<int&&>(value)> x;
template<const auto&& Ref> struct Qualified {};
Qualified<value> y;
template<auto*&& Ref> struct Pointer {};
Pointer<&value> z;
void test() { int automatic; Forward<automatic> x; }

struct NonStructural { mutable int member; };
constexpr NonStructural instance{};
template<auto V> struct ByValue {};
ByValue<instance> by_value;
