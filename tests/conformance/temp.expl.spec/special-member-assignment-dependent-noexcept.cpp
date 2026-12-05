// WP-4620. Reject mismatches and missing specifications in explicit copy
// and move assignment specializations, then accept matching replacements.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++14
//@ skip(gcc): GCC warns for omissions and diagnoses the subsequent definitions as redefinitions
//@ diag: 23:36 error "exception specification in declaration does not match previous declaration"
//@ diag: 21:9 note "previous declaration is here"
//@ diag: 25:34 error "'operator=' is missing exception specification 'noexcept(sizeof(int) > 1)'"
//@ diag: 21:9 note "previous declaration is here"
//@ diag: 27:36 error "exception specification in declaration does not match previous declaration"
//@ diag: 21:9 note "previous declaration is here"
//@ diag: 33:36 error "exception specification in declaration does not match previous declaration"
//@ diag: 31:9 note "previous declaration is here"
//@ diag: 35:34 error "'operator=' is missing exception specification 'noexcept(sizeof(int) > 1)'"
//@ diag: 31:9 note "previous declaration is here"
//@ diag: 37:36 error "exception specification in declaration does not match previous declaration"
//@ diag: 31:9 note "previous declaration is here"

template<class T> struct Copy {
  Copy &operator=(const Copy &) noexcept(sizeof(T) > 1);
};
template<> Copy<long> &Copy<long>::operator=(const Copy &) noexcept(false) { return *this; }
template<> Copy<long> &Copy<long>::operator=(const Copy &) noexcept { return *this; }
template<> Copy<int> &Copy<int>::operator=(const Copy &) { return *this; }
template<> Copy<int> &Copy<int>::operator=(const Copy &) noexcept { return *this; }
template<> Copy<char> &Copy<char>::operator=(const Copy &) noexcept(true) { return *this; }
template<> Copy<char> &Copy<char>::operator=(const Copy &) { return *this; }

template<class T> struct Move {
  Move &operator=(Move &&) noexcept(sizeof(T) > 1);
};
template<> Move<long> &Move<long>::operator=(Move &&) noexcept(false) { return *this; }
template<> Move<long> &Move<long>::operator=(Move &&) noexcept { return *this; }
template<> Move<int> &Move<int>::operator=(Move &&) { return *this; }
template<> Move<int> &Move<int>::operator=(Move &&) noexcept { return *this; }
template<> Move<char> &Move<char>::operator=(Move &&) noexcept(true) { return *this; }
template<> Move<char> &Move<char>::operator=(Move &&) { return *this; }

template<class T> T &&value() noexcept;
static_assert(noexcept(value<Copy<long> &>() = value<const Copy<long> &>()), "");
static_assert(!noexcept(value<Copy<char> &>() = value<const Copy<char> &>()), "");
static_assert(noexcept(value<Move<long> &>() = value<Move<long>>()), "");
static_assert(!noexcept(value<Move<char> &>() = value<Move<char>>()), "");
