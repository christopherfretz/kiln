// [dcl.meaning.general]/2: a qualified friend declarator-id whose lookup finds
// matching declarations in distinct target scopes (sibling inline namespaces)
// is ill-formed (ambiguous), for both non-template functions and function
// templates (WP-3825).
//@ expect: compile-fail
//@ strict-diags
//@ xfail(clang): [dcl.meaning.general]/2: clang 19 and 22 befriend the first inline namespace's entity instead of rejecting ambiguity across distinct target scopes
//@ diag: 24:19 error "reference to 'g' is ambiguous"
//@ diag: 20:29 note "candidate found by name lookup is 'N::I1::g'"
//@ diag: 21:29 note "candidate found by name lookup is 'N::I2::g'"
//@ diag: 25:37 error "reference to 'peek' is ambiguous"
//@ diag: 20:59 note "candidate found by name lookup is 'N::I1::peek'"
//@ diag: 21:59 note "candidate found by name lookup is 'N::I2::peek'"
//@ diag: 27:48 error "'secret' is a private member of 'N::S'"
//@ diag: 23:26 note "implicitly declared private here"
//@ diag: 28:48 error "'secret' is a private member of 'N::S'"
//@ diag: 23:26 note "implicitly declared private here"

namespace N {
  inline namespace I1 { int g(int); template<class T> int peek(const T&); }
  inline namespace I2 { int g(int); template<class T> int peek(const T&); }
  class S {
    static constexpr int secret = 7;
    friend int N::g(int);
    template<class T> friend int N::peek(const T&);
  };
  inline namespace I1 { int g(int) { return S::secret; } }
  inline namespace I2 { int g(int) { return S::secret; } }
}
