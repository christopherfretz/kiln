// [class.access]/7, [temp.inst]: a generic lambda instantiated from a variable
// initializer checks member access inside its instantiation frame rather than
// queuing into the initializer's delay point, preserving the instantiation
// backtrace note and preventing a befriended variable's context from leaking
// access into the lambda.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 17:44 error "'p' is a private member of 'W'"
//@ diag: 18:11 note "in instantiation of function template specialization"
//@ diag: 16:32 note "declared private here"
//@ diag: 20:44 error "'p' is a private member of 'W'"
//@ diag: 22:14 note "in instantiation of function template specialization"
//@ diag: 16:32 note "declared private here"
struct V;
struct W { private: static int p(); friend struct V; };
auto l1 = [](auto a) { return decltype(a)::p(); };
int x = l1(W{});

auto l2 = [](auto a) { return decltype(a)::p(); };
struct V { static int x; };
int V::x = l2(W{});
