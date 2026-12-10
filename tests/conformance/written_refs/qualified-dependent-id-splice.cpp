// A non-dependent splice-scope-specifier head (`[: ^^O :]::`,
// `[: ^^O :]::Nested::`, `[: ^^lib :]::`, `[: ^^alias :]::`, and
// `template [: ^^Box :]<int>::`) is bound at the definition like its plain
// spelling: failed SFINAE deduction attempts whose failure sits inside a
// following bound template-id's arguments commit the same Failed keys as the
// plain spellings (spec/ast.md §18.14.12, [temp.deduct.general]/8, WP-5007).
//@ std: c++26
//@ args: -freflection -fkiln-written-ref-keys
//@ written-refs: qualified-dependent-id-splice.refs
//@ skip(clang): clang does not implement P2996 reflection

namespace lib {
template <class T> struct id { using type = T; };
struct O {
  struct Nested { template <class T> struct In { using type = T; }; };
  template <class T> struct In { using type = T; };
};
template <class T> struct Box { template <class U> struct In { using type = U; }; };
} // namespace lib

namespace alias = lib;

namespace lib {
template <class C> int cls_plain(C &&, typename O::template In<typename C::iterator>::type * = nullptr) { return 1; }
int cls_plain(...) { return 2; }
int use_cls_plain() { return cls_plain(1); }

template <class C> int cls_splice(C &&, typename [: ^^O :]::template In<typename C::iterator>::type * = nullptr) { return 1; }
int cls_splice(...) { return 2; }
int use_cls_splice() { return cls_splice(1); }

template <class C> int chain_plain(C &&, typename O::Nested::template In<typename C::iterator>::type * = nullptr) { return 1; }
int chain_plain(...) { return 2; }
int use_chain_plain() { return chain_plain(1); }

template <class C> int chain_splice(C &&, typename [: ^^O :]::Nested::template In<typename C::iterator>::type * = nullptr) { return 1; }
int chain_splice(...) { return 2; }
int use_chain_splice() { return chain_splice(1); }

template <class C> int ns_plain(C &&, typename lib::template id<typename C::iterator>::type * = nullptr) { return 1; }
int ns_plain(...) { return 2; }
int use_ns_plain() { return ns_plain(1); }

template <class C> int ns_splice(C &&, typename [: ^^lib :]::template id<typename C::iterator>::type * = nullptr) { return 1; }
int ns_splice(...) { return 2; }
int use_ns_splice() { return ns_splice(1); }

template <class C> int alias_plain(C &&, typename alias::template id<typename C::iterator>::type * = nullptr) { return 1; }
int alias_plain(...) { return 2; }
int use_alias_plain() { return alias_plain(1); }

template <class C> int alias_splice(C &&, typename [: ^^alias :]::template id<typename C::iterator>::type * = nullptr) { return 1; }
int alias_splice(...) { return 2; }
int use_alias_splice() { return alias_splice(1); }

template <class C> int tid_plain(C &&, typename Box<int>::template In<typename C::iterator>::type * = nullptr) { return 1; }
int tid_plain(...) { return 2; }
int use_tid_plain() { return tid_plain(1); }

template <class C> int tid_splice(C &&, typename template [: ^^Box :]<int>::template In<typename C::iterator>::type * = nullptr) { return 1; }
int tid_splice(...) { return 2; }
int use_tid_splice() { return tid_splice(1); }
} // namespace lib
