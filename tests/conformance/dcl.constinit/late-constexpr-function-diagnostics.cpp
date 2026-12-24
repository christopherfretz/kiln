// A `const` variable whose initializer calls a `constexpr` function that is
// defined only later is no constant, also after the definition: an array
// bound that reads it is not folded either ([dcl.constexpr], [expr.const];
// clang keeps the verdict of the declaration). A `constinit` variable of
// that kind is an error (WP-5584).
//@ expect: compile-fail
// kiln adds a note: late-constexpr-function-note.cpp has the whole list.
//@ diag: 29:15 error "variable does not have a constant initializer"
//@ diag: 29:1 note "required by 'constinit' specifier here"
//@ diag: 29:25 note "undefined function 'late' cannot be used in a constant expression"
//@ diag: 26:15 note "declared here"
//@ diag: 30:18 error "variable does not have a constant initializer"
//@ diag: 30:1 note "required by 'constinit' specifier here"
//@ diag: 27:29 note "undefined function 'late' cannot be used in a constant expression"
//@ diag: 26:15 note "declared here"
//@ diag: 32:11 warning "variable length arrays in C++ are a Clang extension"
//@ diag: 32:11 note "initializer of 'early' is not a constant expression"
//@ diag: 28:11 note "declared here"
//@ diag: 32:5 error "variable length array declaration not allowed at file scope"
//@ diag: 33:15 error "static assertion expression is not an integral constant expression"
//@ diag: 33:15 note "initializer of 'early' is not a constant expression"
//@ diag: 28:11 note "declared here"
//@ diag: 35:7 error "non-type template argument is not a constant expression"
//@ diag: 35:7 note "initializer of 'early' is not a constant expression"
//@ diag: 28:11 note "declared here"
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
