// [class.friend]/6: a function template specialization cannot be defined in a
// friend declaration (unqualified identifier, overloaded operator, literal
// operator, allocation/deallocation operators, function-try-block, = delete,
// = default, and inside an uninstantiated class template). Unqualified
// `template<...> friend ... name<>(...)` is a function template partial
// specialization.
//@ expect: compile-fail
//@ strict-diags
//@ args: -ferror-limit=0
//@ diag: 44:15 error "friend function specialization cannot be defined"
//@ diag: 47:15 error "friend function specialization cannot be defined"
//@ diag: 50:15 error "friend function specialization cannot be defined"
//@ diag: 53:15 error "friend function specialization cannot be defined"
//@ diag: 56:15 error "friend function specialization cannot be defined"
//@ diag: 56:27 error "only special member functions and comparison operators may be defaulted"
//@ diag: 59:34 error "function template partial specialization is not allowed"
//@ diag: 63:15 error "friend function specialization cannot be defined"
//@ diag: 66:15 error "friend function specialization cannot be defined"
//@ diag: 66:15 error "defaulting this equality comparison operator is not allowed because it was already declared outside the class"
//@ diag: 66:15 note "previous declaration is here"
//@ diag: 69:34 error "function template partial specialization is not allowed"
//@ diag: 73:34 error "function template partial specialization is not allowed"
//@ diag: 74:34 error "function template partial specialization is not allowed"
//@ diag: 78:15 error "friend function specialization cannot be defined"
//@ diag: 79:16 error "friend function specialization cannot be defined"
//@ diag: 80:15 error "friend function specialization cannot be defined"
//@ diag: 81:16 error "friend function specialization cannot be defined"
//@ diag: 82:14 error "friend function specialization cannot be defined"
//@ diag: 86:15 error "friend function specialization cannot be defined"
//@ diag: 89:15 error "friend function specialization cannot be defined"
//@ diag: 92:15 error "friend function specialization cannot be defined"
//@ diag: 92:28 error "only special member functions and comparison operators may be defaulted"
using size_t = decltype(sizeof(0));
struct Tag {};
template <class T> void g(T *);
template <class T> bool operator==(T, T);
template <class T> void operator delete(void *, T *) noexcept;
template <class T> void *operator new(size_t, T *) noexcept;
template <class T> void operator delete[](void *, T *) noexcept;
template <class T> void *operator new[](size_t, T *) noexcept;
template <char... Cs> int operator""_x();

struct B1 {
  friend void g<>(B1 *) {}
};
struct B2 {
  friend void g<B2>(B2 *) {}
};
struct B3 {
  friend void g<>(B3 *) try {} catch (...) {}
};
struct B4 {
  friend void g<>(B4 *) = delete;
};
struct B5 {
  friend void g<>(B5 *) = default;
};
struct B6 {
  template <class T> friend void g<>(B6 *) {}
};

struct C1 {
  friend bool operator==<>(C1, C1) { return true; }
};
struct C2 {
  friend bool operator==<>(C2, C2) = default;
};
struct C3 {
  template <class T> friend bool operator==<>(C3, C3) { return true; }
};

struct NoPrior {
  template <class T> friend bool operator!=<>(NoPrior, NoPrior) { return false; }
  template <class T> friend void undecl_fn<>(NoPrior *) {}
};

struct Alloc {
  friend void operator delete<>(void *, Tag *) noexcept {}
  friend void *operator new<>(size_t, Tag *) noexcept { return nullptr; }
  friend void operator delete[]<>(void *, Tag *) noexcept {}
  friend void *operator new[]<>(size_t, Tag *) noexcept { return nullptr; }
  friend int operator""_x<'1'>() { return 1; }
};

template <class U> struct TB1 {
  friend void g<>(TB1 *) {}
};
template <class U> struct TB2 {
  friend void g<>(TB2 *) = delete;
};
template <class U> struct TB3 {
  friend void g<>(TB3 *) = default;
};
