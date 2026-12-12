// [class.temporary]/4, [stmt.return]/6, [expr.const]/5.8: the temporaries
// of an instantiated `return` operand or default argument are destroyed at
// the end of their full-expression, so a reference, reference member or
// pointer to one that outlives it reads an object outside its lifetime.
// The fix that keeps them alive through the instantiated conversion
// (instantiated-return-temporary-constexpr-cxx17.cpp) leaves these
// rejected, with clang's diagnostics.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 57:55 warning "returning reference to local temporary object"
//@ diag: 57:55 warning "returning reference to local temporary object"
//@ diag: 58:18 note "::operator()<int>' requested here"
//@ diag: 58:15 error "static assertion expression is not an integral constant expression"
//@ diag: 58:15 note "read of temporary whose lifetime has ended"
//@ diag: 57:55 note "temporary created here"
//@ diag: 62:15 error "static assertion expression is not an integral constant expression"
//@ diag: 61:56 note "read of object outside its lifetime is not allowed in a constant expression"
//@ diag: 62:15 note "in call to 'member.operator()<int>(0)'"
//@ diag: 65:15 error "static assertion expression is not an integral constant expression"
//@ diag: 64:66 note "read of object outside its lifetime is not allowed in a constant expression"
//@ diag: 65:15 note "in call to 'ptr.operator()<int>(0)'"
//@ diag: 68:70 warning "returning reference to local temporary object"
//@ diag: 68:70 warning "returning reference to local temporary object"
//@ diag: 68:61 note "while substituting into a lambda expression here"
//@ diag: 70:24 note "in instantiation of member function 'MT<int>::g' requested here"
//@ diag: 68:70 warning "returning reference to local temporary object"
//@ diag: 68:37 note "in instantiation of function template specialization 'MT<int>::g()::"
//@ diag: 70:24 note "in instantiation of member function 'MT<int>::g' requested here"
//@ diag: 70:15 error "static assertion expression is not an integral constant expression"
//@ diag: 68:37 note "read of temporary whose lifetime has ended"
//@ diag: 70:15 note "in call to 'g()'"
//@ diag: 68:70 note "temporary created here"
//@ diag: 72:56 warning "returning reference to local temporary object"
//@ diag: 72:56 warning "returning reference to local temporary object"
//@ diag: 73:15 note "in instantiation of function template specialization 'fn<int>' requested here"
//@ diag: 73:15 error "static assertion expression is not an integral constant expression"
//@ diag: 73:15 note "read of temporary whose lifetime has ended"
//@ diag: 72:56 note "temporary created here"
//@ diag: 78:15 error "static assertion expression is not an integral constant expression"
//@ diag: 77:61 note "read of object outside its lifetime is not allowed in a constant expression"
//@ diag: 78:15 note "in call to 'keep()'"
//@ diag: 80:15 error "static assertion expression is not an integral constant expression"
//@ diag: 79:78 note "read of object outside its lifetime is not allowed in a constant expression"
//@ diag: 80:15 note "in call to 'keep_t<int>()'"

struct X {
  int v;
  constexpr X(int) : v(1) {}
  constexpr const X *self() const { return this; }
};
struct R {
  const int &r;
  constexpr R(const int &x) : r(x) {}
};
// A reference to a member of a temporary returned from a generic lambda.
constexpr auto ref = [](auto) -> const int & { return X(0).v; };
static_assert(ref(0) == 1);
// A reference member bound to a temporary destroyed at the end of the
// object's initialization.
constexpr auto member = [](auto) { R q(X(0).v); return q.r; };
static_assert(member(0) == 1);
// A pointer to a temporary read after its full-expression.
constexpr auto ptr = [](auto) { const X *p = X(0).self(); return p->v; };
static_assert(ptr(0) == 1);
// The reference return in a generic lambda in a member of a class template.
template <class T> struct MT {
  static constexpr int g() { return [](auto) -> const int & { return X(0).v; }(0); }
};
static_assert(MT<int>::g() == 1);
// A function template returning a reference to a member of a temporary.
template <class T> constexpr const int &fn(T) { return X(0).v; }
static_assert(fn(0) == 1);
// A reference to a default argument's temporary kept past the call's
// full-expression, in a function and in a function template.
template <class T> constexpr const T &by_ref(const T &r = X(0).v) { return r; }
constexpr int keep() { const int &r = by_ref<int>(); return r; }
static_assert(keep() == 1);
template <class T> constexpr int keep_t() { const T &r = by_ref<T>(); return r; }
static_assert(keep_t<int>() == 1);
