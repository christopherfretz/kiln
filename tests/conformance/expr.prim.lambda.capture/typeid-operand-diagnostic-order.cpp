//@ expect: compile-fail
//@ std: c++20
//@ args: -Werror=potentially-evaluated-expression -ferror-limit=1
//@ strict-diags
//@ diag: 18:43 error "variable 'n' cannot be implicitly captured in a lambda with no capture-default specified"
//@ diag: 18:12 note "'n' declared here"
//@ diag: 18:23 note "lambda expression begins here"
//@ diag: 18:24 note "capture 'n' by value"
//@ diag: 18:24 note "capture 'n' by reference"
//@ diag: 18:24 note "default capture by value"
//@ diag: 18:24 note "default capture by reference"
// WP-5658: the operand of an evaluated `typeid` is named, and so captured,
// before the warning about its side effects: with a limit of one error only the
// capture is reported.
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P(); };
P &g(int);
void f(int n) { (void)[] { (void)typeid(g(n)); }; }
