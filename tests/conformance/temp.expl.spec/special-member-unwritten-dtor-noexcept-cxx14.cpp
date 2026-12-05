// WP-4620, [except.spec]. An unwritten destructor specification can match
// the instantiated non-throwing specification even before C++17.
//@ expect: compile-ok
//@ strict-diags
//@ std: c++14
//@ diag: 12:21 warning "function previously declared with an explicit exception specification redeclared with an implicit exception specification"
//@ diag: 10:3 note "previous declaration is here"

template<class T> struct H {
  ~H() noexcept(sizeof(T) > 1);
};
template<> H<long>::~H() {}
static_assert(noexcept(H<long>().~H()), "");
