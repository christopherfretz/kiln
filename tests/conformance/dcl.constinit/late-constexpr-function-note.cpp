// late-constexpr-function-diagnostics.cpp with every diagnostic of kiln, whose
// note names the definition that came too late; clang has no such note
// (WP-5804).
//@ skip(clang): the note is of kiln only
//@ expect: compile-fail
//@ strict-diags
//@ diag: 31:15 error "variable does not have a constant initializer"
//@ diag: 31:1 note "required by 'constinit' specifier here"
//@ diag: 31:25 note "undefined function 'late' cannot be used in a constant expression"
//@ diag: 28:15 note "declared here"
//@ diag: 32:18 error "variable does not have a constant initializer"
//@ diag: 32:1 note "required by 'constinit' specifier here"
//@ diag: 29:29 note "undefined function 'late' cannot be used in a constant expression"
//@ diag: 28:15 note "declared here"
//@ diag: 34:11 warning "variable length arrays in C++ are a Clang extension"
//@ diag: 34:11 note "initializer of 'early' is not a constant expression"
//@ diag: 30:11 note "declared here"
//@ diag: 33:15 note "kiln: 'late' was defined only after 'early' was initialized"
//@ diag: 34:5 error "variable length array declaration not allowed at file scope"
//@ diag: 35:15 error "static assertion expression is not an integral constant expression"
//@ diag: 35:15 note "initializer of 'early' is not a constant expression"
//@ diag: 30:11 note "declared here"
//@ diag: 33:15 note "kiln: 'late' was defined only after 'early' was initialized"
//@ diag: 37:7 error "non-type template argument is not a constant expression"
//@ diag: 37:7 note "initializer of 'early' is not a constant expression"
//@ diag: 30:11 note "declared here"
//@ diag: 33:15 note "kiln: 'late' was defined only after 'early' was initialized"
constexpr int late();
struct Member { int value = late(); };
const int early = late();
constinit int checked = late();
constinit Member object{};
constexpr int late() { return 7; }
int bound[early];
static_assert(early == 7, "");
template <int N> struct Param {};
Param<early> param;
const int after = late();
int right[after];
static_assert(sizeof(right) == 7 * sizeof(int), "");
static const int in_static = late();
Param<in_static> fine;
