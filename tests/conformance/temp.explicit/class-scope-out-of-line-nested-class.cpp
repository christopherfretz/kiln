// [temp.explicit]/3 (WP-4138): a member class of a class-scope explicit
// specialization defined out-of-line at namespace scope (`OutN`) is a
// non-templated type and cannot be explicitly instantiated; before its
// out-of-line definition (`UndefN`) it is an undefined member class.
// In-class member classes (`N`, `N::Deep`) remain valid explicit instantiations.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 32:1 error "explicit instantiation of non-templated type 'O<char>::I<int>::OutN'"
//@ diag: 29:25 note "non-templated declaration is here"
//@ diag: 33:8 error "explicit instantiation of non-templated type 'O<char>::I<int>::OutN'"
//@ diag: 29:25 note "non-templated declaration is here"
//@ diag: 34:1 error "explicit instantiation of undefined member class 'UndefN' of class template 'O<char>::I<int>'"
//@ diag: 25:12 note "forward declaration of 'UndefN'"
//@ diag: 35:8 error "explicit instantiation of undefined member class 'UndefN' of class template 'O<char>::I<int>'"
//@ diag: 25:12 note "forward declaration of 'UndefN'"
//@ diag: 40:1 error "explicit instantiation of non-templated type 'X<int>::N'"
//@ diag: 39:16 note "non-templated declaration is here"
template <class T> struct O {
  template <class U> struct I {};
  template <> struct I<int> {
    struct N {
      struct Deep { int y; };
    };
    struct OutN;
    struct UndefN;
  };
};

struct O<char>::I<int>::OutN { int x; };

// Ill-formed: out-of-line defined OutN is non-templated; UndefN is undefined.
template struct O<char>::I<int>::OutN;
extern template struct O<char>::I<int>::OutN;
template struct O<char>::I<int>::UndefN;
extern template struct O<char>::I<int>::UndefN;

template <class T> struct X {};
template <> struct X<int> { struct N; };
struct X<int>::N { int x; };
template struct X<int>::N;

// Well-formed: in-class member classes of an instantiated specialization.
template struct O<char>::I<int>::N;
template struct O<short>::I<int>::N::Deep;
extern template struct O<long>::I<int>::N;
