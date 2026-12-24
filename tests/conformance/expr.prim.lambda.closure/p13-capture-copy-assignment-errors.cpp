// [expr.prim.lambda.closure]/13: assigning to a closure whose capture has a
// class with a non-trivial copy assignment operator, or to a class that
// holds one, is ill-formed (WP-5832; p13-capture-copy-assignment.cpp).
//@ std: c++17..
//@ expect: compile-fail
//@ strict-diags
//@ diag: 42:33 error "object of type 'L' (aka '(lambda at tests/conformance/expr.prim.lambda.closure/p13-capture-copy-assignment-errors.cpp:37:10)') cannot be assigned because its copy assignment operator is implicitly deleted"
//@ diag: 37:10 note "lambda expression begins here"
//@ diag: 43:27 error "object of type 'L' (aka '(lambda at tests/conformance/expr.prim.lambda.closure/p13-capture-copy-assignment-errors.cpp:37:10)') cannot be assigned because its copy assignment operator is implicitly deleted"
//@ diag: 37:10 note "lambda expression begins here"
//@ diag: 44:39 error "object of type 'L' (aka '(lambda at tests/conformance/expr.prim.lambda.closure/p13-capture-copy-assignment-errors.cpp:37:10)') cannot be assigned because its copy assignment operator is implicitly deleted"
//@ diag: 37:10 note "lambda expression begins here"
//@ diag: 45:35 error "object of type 'M' cannot be assigned because its copy assignment operator is implicitly deleted"
//@ diag: 39:14 note "copy assignment operator of 'M' is implicitly deleted because field 'm' has a deleted copy assignment operator"
//@ diag: 37:10 note "lambda expression begins here"
//@ diag: 46:33 error "object of type 'B' cannot be assigned because its copy assignment operator is implicitly deleted"
//@ diag: 40:12 note "copy assignment operator of 'B' is implicitly deleted because base class 'L' (aka '(lambda at tests/conformance/expr.prim.lambda.closure/p13-capture-copy-assignment-errors.cpp:37:10)') has a deleted copy assignment operator"
//@ diag: 37:10 note "lambda expression begins here"
//@ diag: 49:5 error "object of type '(lambda at tests/conformance/expr.prim.lambda.closure/p13-capture-copy-assignment-errors.cpp:48:12)' cannot be assigned because its copy assignment operator is implicitly deleted"
//@ diag: 48:12 note "lambda expression begins here"
//@ diag: 51:5 error "object of type '(lambda at tests/conformance/expr.prim.lambda.closure/p13-capture-copy-assignment-errors.cpp:50:12)' cannot be assigned because its copy assignment operator is implicitly deleted"
//@ diag: 50:12 note "lambda expression begins here"
//@ diag: 53:5 error "object of type '(lambda at tests/conformance/expr.prim.lambda.closure/p13-capture-copy-assignment-errors.cpp:52:12)' cannot be assigned because its copy assignment operator is implicitly deleted"
//@ diag: 52:12 note "lambda expression begins here"
//@ diag: 55:57 error "object of type '(lambda at tests/conformance/expr.prim.lambda.closure/p13-capture-copy-assignment-errors.cpp:37:10)' cannot be assigned because its copy assignment operator is implicitly deleted"
//@ diag: 56:15 note "in instantiation of function template specialization 'dependent<(lambda at tests/conformance/expr.prim.lambda.closure/p13-capture-copy-assignment-errors.cpp:37:10)>' requested here"
//@ diag: 37:10 note "lambda expression begins here"
//@ diag: 58:7 error "defaulting this copy assignment operator would delete it after its first declaration"
//@ diag: 57:14 note "copy assignment operator of 'D' is implicitly deleted because field 'm' has a deleted copy assignment operator"
//@ diag: 37:10 note "lambda expression begins here"
struct N {
  N() noexcept;
  N(const N &) noexcept;
  N &operator=(const N &) noexcept;
};
extern N n;
auto l = [n = n] {};
using L = decltype(l);
struct M { L m; };
struct B : L { B(const L &); };
struct To { operator L() const; };
void copy(L &a, const L &b) { a = b; }
void move(L &a, L &b) { a = static_cast<L &&>(b); }
void converted(L &a, const To &b) { a = b; }
void member(M &a, const M &b) { a = b; }
void base(B &a, const B &b) { a = b; }
void local(N p) {
  auto c = [=] { (void)&p; };
  c = c;
  auto m = [p]() mutable {};
  m = m;
  auto r = [&p] {};
  r = r;
}
template <class T> void dependent(T &a, const T &b) { a = b; }
template void dependent(L &, const L &);
struct D { L m; D &operator=(const D &); };
D &D::operator=(const D &) = default;
