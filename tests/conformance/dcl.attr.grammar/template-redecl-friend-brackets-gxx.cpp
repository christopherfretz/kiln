// `[[...]]` between the class-key and the name in a friend declaration of a
// class template: it gives the specializations no layout attribute and no
// `unused`, as in g++ 13, 14 and 16.1, which ignore it with a warning. clang
// 22 and 19 reject it ("an attribute list cannot appear here"); kiln still
// accepts it without a diagnostic (WP-5835). On a declaration that is no
// friend it counts. spec/sema-templates.md "Attributes of a specialization"
// (WP-5800).
//@ expect: compile-ok
//@ std: c++20
//@ args: -Wall
//@ strict-diags
//@ skip(clang): clang rejects an attribute list there
//@ diag: 46:21 warning "unused variable 'maybe_unused_friend'"
//@ diag: 47:21 warning "unused variable 'gnu_unused_friend'"
template <class T> struct Packed;
struct F1 { template <class T> friend struct [[gnu::packed]] Packed; };
template <class T> struct Packed { char c; T i; };
static_assert(sizeof(Packed<int>) == 8 && alignof(Packed<int>) == 4);
template <class T> struct Aligned;
struct F2 { template <class T> friend struct [[gnu::aligned(64)]] Aligned; };
template <class T> struct Aligned { char c; T i; };
static_assert(sizeof(Aligned<int>) == 8 && alignof(Aligned<int>) == 4);
template <class U> struct Outer {
  struct Member;
  friend struct [[gnu::packed]] Member;
  struct Member { char c; U i; };
};
static_assert(sizeof(Outer<int>::Member) == 8);
template <class T> struct Maybe;
struct F3 { template <class T> friend struct [[maybe_unused]] Maybe; };
template <class T> struct Maybe { T i; };
template <class T> struct Gnu;
struct F4 { template <class T> friend struct [[gnu::unused]] Gnu; };
template <class T> struct Gnu { T i; };

// No friend: these count (`[[maybe_unused]]` as in clang; g++ ignores it).
template <class T> struct [[gnu::packed]] PlainPacked;
template <class T> struct PlainPacked { char c; T i; };
static_assert(sizeof(PlainPacked<int>) == 5);
template <class T> struct [[gnu::aligned(64)]] PlainAligned;
template <class T> struct PlainAligned { char c; T i; };
static_assert(sizeof(PlainAligned<int>) == 64);
template <class T> struct [[maybe_unused]] PlainMaybe;
template <class T> struct PlainMaybe { T i; };
void use() {
  Maybe<int>        maybe_unused_friend;
  Gnu<int>          gnu_unused_friend;
  PlainMaybe<int> plain;
}
