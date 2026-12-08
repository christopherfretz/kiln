// [temp.deduct.funcaddr], [conv.fctptr], [except.spec]: taking the address of
// an overloaded noexcept function template whose parameters are in non-deduced
// contexts resolves against both non-noexcept and noexcept function pointer
// and reference target types, including cv-qualified types.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags

template <class T> struct remove_ref { using type = T; };
template <class T> struct remove_ref<T&> { using type = T; };
template <class T> struct remove_ref<T&&> { using type = T; };

template <class T> T&& fw(typename remove_ref<T>::type& t) noexcept;
template <class T> T&& fw(typename remove_ref<T>::type&& t) noexcept;

// Non-noexcept target function pointers (function pointer conversion).
int&& (*pf1)(int&) = &fw<int>;
int&& (*pf2)(int&&) = &fw<int>;
int& (*pf3)(int&) = &fw<int&>;

// Explicit noexcept target function pointers.
int&& (*pf4)(int&) noexcept = &fw<int>;
int&& (*pf5)(int&&) noexcept = &fw<int>;
int& (*pf6)(int&) noexcept = &fw<int&>;

// const / volatile / const volatile specializations.
const int&& (*pf7)(const int&) = &fw<const int>;
const int&& (*pf8)(const int&&) = &fw<const int>;
volatile int&& (*pf9)(volatile int&) = &fw<volatile int>;
volatile int&& (*pf10)(volatile int&&) = &fw<volatile int>;
const volatile int&& (*pf11)(const volatile int&) noexcept = &fw<const volatile int>;
const volatile int&& (*pf12)(const volatile int&&) noexcept = &fw<const volatile int>;

// Implicit function-to-pointer decay and function references.
int&& (*pf13)(int&) = fw<int>;
int&& (*pf14)(int&&) = fw<int>;
int&& (&rf1)(int&) = fw<int>;
int&& (&rf2)(int&&) = fw<int>;
int&& (&rf3)(int&) noexcept = fw<int>;
int&& (&rf4)(int&&) noexcept = fw<int>;

void take_lref(int&& (*)(int&));
void take_rref(int&& (*)(int&&));
void take_ne(int&& (*)(int&) noexcept);

void check() {
  take_lref(&fw<int>);
  take_rref(&fw<int>);
  take_ne(&fw<int>);
  auto p1 = static_cast<int&& (*)(int&)>(&fw<int>);
  auto p2 = static_cast<int&& (*)(int&&)>(&fw<int>);
  auto p3 = static_cast<int&& (*)(int&) noexcept>(&fw<int>);
  (void)p1; (void)p2; (void)p3;
}
