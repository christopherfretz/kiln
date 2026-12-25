// clang `warn_unused_result` on a friend declaration of a class template or of
// a class in a template: which specializations have it. g++ has it on
// functions alone. spec/sema-templates.md "Attributes of a specialization"
// (WP-5800).
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ requires: clang>=22.0.0
//@ diag: 42:3 warning "ignoring return value of type 'First<int>' declared with 'warn_unused_result' attribute"
//@ diag: 43:3 warning "ignoring return value of type 'In<int>' declared with 'warn_unused_result' attribute"
//@ diag: 44:3 warning "ignoring return value of type 'Redeclared<int>' declared with 'warn_unused_result' attribute"
//@ diag: 47:3 warning "ignoring return value of type 'Member' declared with 'warn_unused_result' attribute"
#define RESULT __attribute__((warn_unused_result))
template <class T> struct Later;
struct F1 { template <class T> friend struct RESULT Later; };
template <class T> struct Later { T i; };
struct F2 { template <class T> friend struct RESULT First; };
template <class T> struct First { T i; };
struct Outer {
  template <class T> struct In;
  template <class T> friend struct RESULT In;
  template <class T> struct In { T i; };
  template <class T> struct Redeclared;
  template <class T> friend struct RESULT Redeclared;
  template <class T> struct Redeclared;
  template <class T> struct Out;
  template <class T> friend struct RESULT Out;
};
template <class T> struct Outer::Redeclared { T i; };
template <class T> struct Outer::Out { T i; };
template <class U> struct OuterTemplate {
  template <class T> struct In;
  template <class T> friend struct RESULT In;
  template <class T> struct In { T i; };
  struct Member;
  friend struct RESULT Member;
  struct Member { U i; };
};
template <class T> T make();
void use() {
  make<Later<int>>();
  make<First<int>>();
  make<Outer::In<int>>();
  make<Outer::Redeclared<int>>();
  make<Outer::Out<int>>();
  make<OuterTemplate<int>::In<int>>();
  make<OuterTemplate<int>::Member>();
}
