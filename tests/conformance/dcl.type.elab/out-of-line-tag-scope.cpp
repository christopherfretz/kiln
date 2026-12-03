// [dcl.type.elab]/4, [basic.scope.pdecl]/7, [dcl.meaning]:
// An elaborated-type-specifier introducing a new tag inside a non-friend
// qualified out-of-line definition or declarator (after the declarator-id)
// declares the tag in the smallest enclosing namespace of the declaration's
// qualifier scope — not the lexical namespace — while a tag inside a function
// body or constructor member-initializer belongs to block scope, and a tag
// before the declarator-id or inside a declarator-id's template-argument-list
// belongs to the lexical namespace (matching Clang 19 & 22; WP-4055).
//@ expect: compile-ok
//@ strict-diags

template <class T> struct Base {};

// 1. Out-of-line class body: member field, base-clause, member function
//    parameter, NSDMI, inline member default arg, inline member body,
//    namespace alias, inline namespace.
namespace n1 {
struct C;
}
struct n1::C : Base<struct BaseFresh1 *> {
  struct FieldFresh1 *p;
  void m(struct ParamFresh1 *);
  int nsdmi = sizeof(struct NsdmiFresh1 *);
  void def_m(int = sizeof(struct InlineDefFresh1 *)) {}
  void body_m() {
    struct LocalInInline1 *lp = nullptr;
    LocalInInline1 *lp2 = lp;
    (void)lp2;
  }
};
n1::BaseFresh1 *p1a = nullptr;
n1::FieldFresh1 *p1b = nullptr;
n1::ParamFresh1 *p1c = nullptr;
n1::NsdmiFresh1 *p1d = nullptr;
n1::InlineDefFresh1 *p1e = nullptr;
static_assert(__is_same(decltype(n1::C::p), n1::FieldFresh1 *));

namespace n1_alias_target {
struct C;
}
namespace n1_alias = n1_alias_target;
struct n1_alias::C {
  struct AliasFresh *p;
};
n1_alias_target::AliasFresh *p1f = nullptr;

namespace n1_inl {
inline namespace v1 {
struct C;
void f(int);
} // namespace v1
} // namespace n1_inl
struct n1_inl::C {
  struct InlClassFresh *p;
};
void n1_inl::f(int = sizeof(struct InlDefFresh *)) {}
n1_inl::InlClassFresh *p1g = nullptr;
n1_inl::InlDefFresh *p1h = nullptr;

// 2. Out-of-line member function body, free function body, local class inside
//    body, and constructor member-initializer all declare in block scope.
namespace n2 {
struct C {
  int x;
  C();
  void m();
};
void f();
} // namespace n2
n2::C::C() : x(sizeof(struct CtorLocal *)) {
  CtorLocal *p = nullptr;
  (void)p;
}
void n2::C::m() {
  struct MemLocal *p = nullptr;
  MemLocal *q = p;
  (void)q;
  struct Inner {
    struct InnerLocal *ip;
  };
  InnerLocal *r = nullptr;
  (void)r;
}
void n2::f() {
  struct FreeLocal *p = nullptr;
  FreeLocal *q = p;
  (void)q;
}

// 3. Out-of-line default arguments (free function, member function, alias).
namespace n3 {
void f(int);
struct C {
  void m(int);
};
} // namespace n3
void n3::f(int = sizeof(struct DefFreeFresh *)) {}
void n3::C::m(int = sizeof(struct DefMemFresh *)) {}
n3::DefFreeFresh *p3a = nullptr;
n3::DefMemFresh *p3b = nullptr;

namespace n3_alias_target {
void f(int);
}
namespace n3_alias = n3_alias_target;
void n3_alias::f(int = sizeof(struct DefAliasFresh *)) {}
n3_alias_target::DefAliasFresh *p3c = nullptr;

// 4. Out-of-line static data member and namespace variable initializers vs
//    leading type-specifier before declarator-id.
namespace n4 {
struct C {
  static int x;
  static struct BeforeTag *sp;
};
extern int gx;
} // namespace n4
int n4::C::x = sizeof(struct InitMemFresh *);
int n4::gx = sizeof(struct InitNsFresh *);
n4::InitMemFresh *p4a = nullptr;
n4::InitNsFresh *p4b = nullptr;

struct LeadingTag;
namespace n4b {
struct C {
  static ::LeadingTag *p;
};
} // namespace n4b
struct LeadingTag *n4b::C::p = nullptr;
static_assert(__is_same(decltype(n4b::C::p), ::LeadingTag *));

// 5. Nested classes defined out of line.
namespace n5 {
struct A {
  struct B;
};
} // namespace n5
struct n5::A::B {
  struct NestedFresh *p;
};
n5::NestedFresh *p5 = nullptr;
static_assert(__is_same(decltype(n5::A::B::p), n5::NestedFresh *));

// 6. Templates: class template body, explicit specialization, partial
//    specialization, nested class of class template, member class template &
//    partial specialization, static data member & variable template
//    initializers, function template specialization params vs template-args,
//    trailing return type, and noexcept-specifier.
namespace n6 {
template <class T> struct CT;
template <class T> struct Outer {
  struct Inner;
  template <class U> struct MT;
  static int sx;
};
template <class T> extern int vt;
struct S {
  template <class T> static int mvt;
  template <class T> static constexpr int m(T *) { return 1; }
  decltype(sizeof(void *)) tr();
};
template <class T> constexpr int fn(T *) { return 1; }
decltype(sizeof(void *)) ftr();
void fno() noexcept(true);
} // namespace n6

template <class T> struct n6::CT {
  struct PrimaryFresh *p;
};
template <> struct n6::CT<int> {
  struct ExplSpecFresh *p;
};
template <class T> struct n6::CT<T *> {
  struct PartialSpecFresh *p;
};
template <class T> struct n6::Outer<T>::Inner {
  struct NestedTmplFresh *p;
};
template <class T> template <class U> struct n6::Outer<T>::MT {
  struct MemTmplFresh *p;
};
template <class T> template <class U> struct n6::Outer<T>::MT<U *> {
  struct MemTmplPartialFresh *p;
};
template <class T> int n6::Outer<T>::sx = sizeof(struct StaticTmplInitFresh *);
template <class T> int n6::vt = sizeof(struct VarTmplInitFresh *);
template <class T> int n6::S::mvt = sizeof(struct MemVarTmplInitFresh *);

n6::PrimaryFresh *p6a = nullptr;
n6::ExplSpecFresh *p6b = nullptr;
n6::PartialSpecFresh *p6c = nullptr;
n6::NestedTmplFresh *p6d = nullptr;
n6::MemTmplFresh *p6e = nullptr;
n6::MemTmplPartialFresh *p6f = nullptr;
n6::StaticTmplInitFresh *p6g = nullptr;
n6::VarTmplInitFresh *p6h = nullptr;
n6::MemVarTmplInitFresh *p6i = nullptr;

// Instantiation sees the non-dependent namespace tag.
static_assert(__is_same(decltype(n6::CT<char>::p), n6::PrimaryFresh *));
static_assert(__is_same(decltype(n6::CT<int>::p), n6::ExplSpecFresh *));
static_assert(__is_same(decltype(n6::CT<char *>::p), n6::PartialSpecFresh *));
static_assert(
    __is_same(decltype(n6::Outer<int>::Inner::p), n6::NestedTmplFresh *));
static_assert(
    __is_same(decltype(n6::Outer<int>::MT<char>::p), n6::MemTmplFresh *));
static_assert(__is_same(decltype(n6::Outer<int>::MT<char *>::p),
                        n6::MemTmplPartialFresh *));

// Function template explicit spec: parameter list after declarator-id -> n6;
// template-argument-list on declarator-id -> lexical ::.
template <> constexpr int n6::S::m(struct SpecMemParamFresh *) { return 61; }
template <> constexpr int n6::fn(struct SpecNsParamFresh *) { return 62; }
static_assert(n6::S::m((n6::SpecMemParamFresh *)nullptr) == 61);
static_assert(n6::fn((n6::SpecNsParamFresh *)nullptr) == 62);

template <> constexpr int n6::S::m<struct SpecMemTargFresh>(SpecMemTargFresh *) {
  return 63;
}
template <> constexpr int n6::fn<struct SpecNsTargFresh>(SpecNsTargFresh *) {
  return 64;
}
static_assert(n6::S::m((::SpecMemTargFresh *)nullptr) == 63);
static_assert(n6::fn((::SpecNsTargFresh *)nullptr) == 64);

namespace n6_ct {
template <class T> struct Box;
}
template <> struct n6_ct::Box<struct ClassSpecTargFresh> {};
::ClassSpecTargFresh *p6j = nullptr;

// Trailing return type & noexcept-specifier after declarator-id -> n6.
auto n6::ftr() -> decltype(sizeof(struct TrailingRetFreeFresh *)) { return 0; }
auto n6::S::tr() -> decltype(sizeof(struct TrailingRetMemFresh *)) { return 0; }
void n6::fno() noexcept(sizeof(struct NoexceptFresh *) > 0) {}
n6::TrailingRetFreeFresh *p6k = nullptr;
n6::TrailingRetMemFresh *p6l = nullptr;
n6::NoexceptFresh *p6m = nullptr;

// 7. Friend declarations inside out-of-line class bodies.
namespace n7_other {
template <class T> struct Tmpl;
template <class T> int fs(T *);
} // namespace n7_other
namespace n7 {
struct C;
}
struct n7::C {
  friend struct HiddenFriend7;
  friend void g7(struct FriendParam7 *);
  friend struct HiddenQual7;
  friend int ::n7_other::fs<>(struct HiddenQual7 *);
  friend int ::n7_other::fs<>(struct FreshQual7 *);
  friend struct ::n7_other::Tmpl<struct FreshTmplArg7>;

private:
  static const int secret = 7;
};
namespace n7 {
struct HiddenFriend7 {
  static int get() { return C::secret; }
};
struct HiddenQual7 {};
FriendParam7 *fp7 = nullptr;
FreshQual7 *fq7 = nullptr;
FreshTmplArg7 *ft7 = nullptr;
struct FreshQual7 {};
struct FreshTmplArg7 {};
} // namespace n7
namespace n7_other {
template <class T> struct Tmpl {
  static int get() { return n7::C::secret; }
};
template <class T> int fs(T *) { return n7::C::secret; }
struct HiddenQual7;
struct FreshQual7;
} // namespace n7_other
static_assert(!__is_same(n7::HiddenQual7, n7_other::HiddenQual7));
static_assert(!__is_same(n7::FreshQual7, n7_other::FreshQual7));
int r7a = n7::HiddenFriend7::get();
int r7b = n7_other::fs((n7::HiddenQual7 *)nullptr);
int r7c = n7_other::fs((n7::FreshQual7 *)nullptr);
int r7d = n7_other::Tmpl<n7::FreshTmplArg7>::get();

// 8. Out-of-line definitions inside another enclosing namespace M for M::N::*.
namespace m8 {
namespace n8 {
struct C;
void f(int);
struct D {
  void m(int);
  static int x;
};
} // namespace n8
} // namespace m8

namespace m8 {
struct n8::C {
  struct ClassFresh8 *p;
  friend struct HiddenFriend8;
  friend void g8(struct FriendParam8 *);

private:
  static const int secret = 8;
};
void n8::f(int = sizeof(struct DefFreeFresh8 *)) {}
void n8::D::m(int = sizeof(struct DefMemFresh8 *)) {}
int n8::D::x = sizeof(struct InitFresh8 *);
} // namespace m8

namespace m8 {
namespace n8 {
struct HiddenFriend8 {
  static int get() { return C::secret; }
};
} // namespace n8
} // namespace m8

m8::n8::ClassFresh8 *p8a = nullptr;
m8::n8::FriendParam8 *p8b = nullptr;
m8::n8::DefFreeFresh8 *p8c = nullptr;
m8::n8::DefMemFresh8 *p8d = nullptr;
m8::n8::InitFresh8 *p8e = nullptr;
int r8 = m8::n8::HiddenFriend8::get();

// 9. Control: an already-visible outer tag is found by lookup instead of
//    declaring a new tag in N.
struct ExistingGlobal {};
namespace n9 {
struct C;
}
struct n9::C {
  struct ExistingGlobal *p;
};
static_assert(__is_same(decltype(n9::C::p), ::ExistingGlobal *));
