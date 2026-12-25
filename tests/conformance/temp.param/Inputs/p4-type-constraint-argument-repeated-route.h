#ifndef EXPORT
#define EXPORT
#endif
// Satisfied by a placeholder on line 9 or later.
EXPORT template <class T, int N> concept Since = N >= 9;
EXPORT template <class Z> Since<__builtin_LINE()> auto unused(Z z) { return z; }

// The second placeholder with the same argument, read from this file.
EXPORT template <class Z> Since<__builtin_LINE()> auto returned(Z z) { return z; }
EXPORT template <class Z> auto trailing(Z z) -> Since<__builtin_LINE()> auto { return z; }
EXPORT template <class Z> int local(Z z) {
  Since<__builtin_LINE()> auto r = z;
  return r;
}
EXPORT template <class Z> int allocated(Z z) { return *new Since<__builtin_LINE()> auto(z); }
