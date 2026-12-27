// The first use of every row of nothrow-trait-in-template.h.
#define USE(N, WANT, ...)                                                      \
  static_assert(variable_##N::v<int> == WANT, "variable " #N);                 \
  static_assert(member_##N::M<int>::v == WANT, "static member " #N);           \
  static_assert(member_##N::M<int>::e == WANT, "enumerator " #N);              \
  static_assert(function_##N::f<int>() == WANT, "function " #N);               \
  static_assert(noexcept(specifier_##N::f<int>()) == WANT, "specifier " #N);

ROWS(USE)
