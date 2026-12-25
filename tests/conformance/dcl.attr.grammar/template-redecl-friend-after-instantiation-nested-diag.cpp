// GNU `packed` on a friend declaration after the class's definition, where it
// gives nothing: to a member class instantiated before, one of a member
// template or of a partial specialization, and to a template that the friend's
// name reaches in an inline namespace or from a templated class. Each is
// reported once, as by clang 19 and 22. spec/sema-templates.md "Attributes of
// a specialization" (WP-6197).
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ diag: 30:32 warning "attribute declaration must precede definition"
//@ diag: 24:12 note "previous definition is here"
//@ diag: 42:68 warning "attribute declaration must precede definition"
//@ diag: 38:10 note "previous definition is here"
//@ diag: 54:68 warning "attribute declaration must precede definition"
//@ diag: 50:10 note "previous definition is here"
//@ diag: 63:60 warning "attribute declaration must precede definition"
//@ diag: 61:27 note "previous definition is here"
//@ diag: 68:79 warning "attribute declaration must precede definition"
//@ diag: 67:27 note "previous definition is here"
// A member class of a member template.
namespace member_template {
template <class U> struct K {
  template <class T> struct V {
    struct M { char c; T i; };
    struct G;
  };
};
constexpr int before = sizeof(K<int>::V<int>::M);
template <class U> template <class T> struct K<U>::V<T>::G {
  friend struct __attribute__((packed)) M;
};
static_assert(before == 8 && sizeof(K<int>::V<int>::M) == 8);
}
// A member class of a partial specialization.
namespace partial {
template <class T> struct K {};
template <class T> struct K<T *> {
  struct M { char c; T i; };
  struct G;
};
constexpr int before = sizeof(K<int *>::M);
template <class T> struct K<T *>::G { friend struct __attribute__((packed)) M; };
static_assert(before == 8 && sizeof(K<int *>::M) == 8);
}
// The same, the partial specialization declared before its definition.
namespace declared_partial {
template <class T> struct K {};
template <class T> struct K<T *>;
template <class T> struct K<T *> {
  struct M { char c; T i; };
  struct G;
};
constexpr int before = sizeof(K<int *>::M);
template <class T> struct K<T *>::G { friend struct __attribute__((packed)) M; };
static_assert(before == 8 && sizeof(K<int *>::M) == 8);
}
// Nothing is instantiated before, but the friend's name reaches a template of
// an inline namespace.
namespace outer {
inline namespace n {
template <class T> struct S { char c; T i; };
}
struct F { template <class T> friend struct __attribute__((packed)) S; };
}
// The same for a friend template of a templated class.
namespace templated {
template <class T> struct S { char c; T i; };
template <class U> struct F { template <class T> friend struct __attribute__((packed)) S; };
static_assert(sizeof(S<int>) == 8);
}
