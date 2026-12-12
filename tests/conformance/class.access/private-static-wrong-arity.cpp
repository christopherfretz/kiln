// [class.access]/4, /7, [expr.call]/6: a call to a single private static
// member function with wrong arity diagnoses both the arity error and the
// access error; in a variable initializer access checks are delayed until the
// initializer finishes, so the arity error precedes the access error (matching
// clang 19 and clang 22).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 51:17 error "too few arguments to function call, expected 2, have 1"
//@ diag: 44:14 note "'k' declared here"
//@ diag: 51:12 error "'k' is a private member of 'W'"
//@ diag: 44:14 note "declared private here"
//@ diag: 52:19 error "too many arguments to function call, expected 1, have 2"
//@ diag: 45:14 note "'m' declared here"
//@ diag: 52:12 error "'m' is a private member of 'W'"
//@ diag: 45:14 note "declared private here"
//@ diag: 55:32 error "too few arguments to function call, expected 2, have 1"
//@ diag: 44:14 note "'k' declared here"
//@ diag: 55:27 error "'k' is a private member of 'W'"
//@ diag: 44:14 note "declared private here"
//@ diag: 59:19 error "too few arguments to function call, expected 2, have 1"
//@ diag: 44:14 note "'k' declared here"
//@ diag: 59:14 error "'k' is a private member of 'W'"
//@ diag: 44:14 note "declared private here"
//@ diag: 60:6 error "'k' is a private member of 'W'"
//@ diag: 44:14 note "declared private here"
//@ diag: 60:11 error "too few arguments to function call, expected 2, have 1"
//@ diag: 44:14 note "'k' declared here"
//@ diag: 61:5 error "'n' is a private member of 'W'"
//@ diag: 46:7 note "declared private here"
//@ diag: 61:8 error "too few arguments to function call, expected 2, have 1"
//@ diag: 46:7 note "'n' declared here"
//@ diag: 62:3 error "no matching function for call to 'ov'"
//@ diag: 47:14 note "candidate function not viable: requires 2 arguments, but 1 was provided"
//@ diag: 48:14 note "candidate function not viable: requires 3 arguments, but 1 was provided"
//@ diag: 66:40 error "too few arguments to function call, expected 2, have 1"
//@ diag: 44:14 note "'k' declared here"
//@ diag: 66:35 error "'k' is a private member of 'W'"
//@ diag: 44:14 note "declared private here"
struct K {};
struct W {
private:
  using T = int;
  static int k(const K &, int);
  static int m(const K &);
  int n(int, int);
  static int ov(const K &, int);
  static int ov(int, int, int);
};

int x = W::k(K{});
int y = W::m(K{}, 1);

struct U {
  static const int a = W::k(K{});
};

void f(W &w) {
  int z = W::k(K{});
  W::k(K{});
  w.n(1);
  W::ov(K{});
}

template <class> struct Box { static int v; };
template <> int Box<W::T>::v = W::k(K{});
