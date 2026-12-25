// clang `trivial_abi` on a friend declaration of a class template or of a
// class in a template: whether a specialization is passed by value.
// spec/sema-templates.md "Attributes of a specialization" (WP-5800).
//@ expect: ir
//@ std: c++20
//@ args: --target=aarch64-unknown-linux-gnu
#define TRIVIAL __attribute__((trivial_abi))
// Namespace scope: not on a later declaration, passed by address.
template <class T> struct Later;
struct F1 { template <class T> friend struct TRIVIAL Later; };
template <class T> struct Later { Later(); ~Later(); Later(const Later &); T i; };
void take(Later<int>) {}
// Nor on the second friend.
struct F2 { template <class T> friend struct Second; };
struct F3 { template <class T> friend struct TRIVIAL Second; };
template <class T> struct Second { Second(); ~Second(); Second(const Second &); T i; };
void take(Second<int>) {}
// The first declaration of the template: by value.
struct F4 { template <class T> friend struct TRIVIAL First; };
template <class T> struct First { First(); ~First(); First(const First &); T i; };
void take(First<int>) {}

struct Outer {
  // The next declaration in the class takes it: by value.
  template <class T> struct In;
  template <class T> friend struct TRIVIAL In;
  template <class T> struct In { In(); ~In(); In(const In &); T i; };
  template <class T> struct Redeclared;
  template <class T> friend struct TRIVIAL Redeclared;
  template <class T> struct Redeclared;
  // Also with an attribute on the first declaration.
  template <class T> struct __attribute__((packed)) Packed;
  template <class T> friend struct TRIVIAL Packed;
  template <class T> struct Packed;
  // Another class between the friend and the definition does not take it.
  template <class T> struct Across;
  template <class T> friend struct TRIVIAL Across;
  template <class T> struct Between {
    struct Inner {};
    Between(); ~Between(); Between(const Between &); T i;
  };
  template <class T> struct Across { Across(); ~Across(); Across(const Across &); T i; };
  // The definition is out of the class, or the friend in a nested one: by
  // address.
  template <class T> struct Out;
  template <class T> friend struct TRIVIAL Out;
  template <class T> struct Nested;
  struct N { template <class T> friend struct TRIVIAL Outer::Nested; };
  template <class T> struct Nested { Nested(); ~Nested(); Nested(const Nested &); T i; };
  // After the definition: by address.
  template <class T> struct After { After(); ~After(); After(const After &); T i; };
  template <class T> friend struct TRIVIAL After;
  template <class T> struct After;
};
template <class T> struct Outer::Redeclared { Redeclared(); ~Redeclared(); Redeclared(const Redeclared &); T i; };
template <class T> struct Outer::Packed { Packed(); ~Packed(); Packed(const Packed &); T i; };
template <class T> struct Outer::Out { Out(); ~Out(); Out(const Out &); T i; };
void take(Outer::In<int>) {}
void take(Outer::Redeclared<int>) {}
void take(Outer::Packed<int>) {}
void take(Outer::Between<int>) {}
void take(Outer::Across<int>) {}
void take(Outer::Out<int>) {}
void take(Outer::Nested<int>) {}
void take(Outer::After<int>) {}

// A class of a block: by value, and the caller destroys nothing.
template <class T> auto local() {
  struct S;
  struct F { friend struct TRIVIAL S; };
  struct S { S() {} ~S() {} S(const S &) {} T i; };
  return S();
}
using Local = decltype(local<int>());
extern Local (*const make)();
extern void (*const pass)(Local);
void call() { pass(make()); }

template <class U> struct OuterTemplate {
  // A friend template of a templated class gives nothing: by address.
  template <class T> struct In;
  template <class T> friend struct TRIVIAL In;
  template <class T> struct In { In(); ~In(); In(const In &); T i; };
  // A member class that is no template: by value, by address for the one
  // defined out of the class.
  struct Member;
  friend struct TRIVIAL Member;
  struct Member { Member(); ~Member(); Member(const Member &); U i; };
  struct MemberOut;
  friend struct TRIVIAL MemberOut;
};
template <class U> struct OuterTemplate<U>::MemberOut { MemberOut(); ~MemberOut(); MemberOut(const MemberOut &); U i; };
void take(OuterTemplate<int>::In<int>) {}
void take(OuterTemplate<int>::Member) {}
void take(OuterTemplate<int>::MemberOut) {}
