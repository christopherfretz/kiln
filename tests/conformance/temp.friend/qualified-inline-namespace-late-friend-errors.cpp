// Naming the inline namespace itself excludes the later outer overload.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 13:26 error "friend declaration of 'h' does not match any declaration in namespace 'acme::v1'"
//@ diag: 17:39 note "in instantiation of template class 'S<long>' requested here"
//@ diag: 11:44 note "candidate function has type mismatch at 1st parameter (expected 'long' but has 'int')"
//@ diag: 17:48 error "'secret' is a private member of 'S<long>'"
//@ diag: 15:24 note "declared private here"

namespace acme { inline namespace v1 { int h(int); } }
template<class T> struct S {
  friend int ::acme::v1::h(T);
private:
  static constexpr int secret = 73;
};
namespace acme { int h(long) { return S<long>::secret; } }
