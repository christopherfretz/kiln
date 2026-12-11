// A decidable `__is_convertible` in a base clause is complete (WP-5054,
// spec/ast.md §18.14.11). Overload resolution of `a::begin` tries the
// constrained converting constructor of `ref<Meta()>`, which forms the
// base-clause key `is_convertible<Str, Meta>`. Both operands are complete
// non-template classes (`Str` and `Meta { Str d; }`) and no extent the trait
// reads missed, so the key stays `unaccounted=0` at every compat; a client
// diffing keys between two versions of the file (one where that overload is
// no longer considered) proves it. Controls: the same shape over `Meta2`,
// which also has a field of an unkeyed specialization (`UnkA<long>`, whose
// completion misses), charges through that field; over `Meta3`, whose extra
// field is a clean specialization (`Box<long>`), it stays complete. When the
// overload is not considered (namespace `b`), no key over `Meta4` is formed.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-traits-base-clause.refs

template <bool B> struct bool_constant { static constexpr bool value = B; };
template <class F, class T> struct is_convertible : bool_constant<__is_convertible(F, T)> {};
template <class A, class B> struct is_same : bool_constant<false> {};
template <class A> struct is_same<A, A> : bool_constant<true> {};
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <class T> T &&declval();
template <class T> struct remove_ref { using type = T; };
template <class T> struct remove_ref<T &> { using type = T; };
struct Str { Str(const char *); };
template <class F> struct ref;
template <class R> struct ref<R()> {
  template <class C>
  ref(C &&c,
      typename enable_if<!is_same<typename remove_ref<C>::type, ref>::value>::type * = nullptr,
      typename enable_if<is_convertible<decltype(declval<C>()()), R>::value>::type * = nullptr) {}
  Str operator()() const;
};

// 1. Complete: two complete non-template classes.
struct Meta { Str d; };
namespace a {
int begin(ref<Str()>);
int begin(ref<Meta()>);
}
int use(ref<Str()> d) { return a::begin(d); }

// 2. Charged: `Meta2` reads the completion of `UnkA<long>`, which missed.
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <class T> struct UnkA { using tag = IC<bool, noexcept(W<T>())>; };
struct Meta2 { Str d; UnkA<long> u; };
namespace c {
int begin(ref<Str()>);
int begin(ref<Meta2()>);
}
int use2(ref<Str()> d) { return c::begin(d); }

// 3. Complete: a field of a clean specialization.
template <class T> struct Box { T t; };
struct Meta3 { Str d; Box<long> b; };
namespace e {
int begin(ref<Str()>);
int begin(ref<Meta3()>);
}
int use3(ref<Str()> d) { return e::begin(d); }

// 4. Not formed: the `Meta4` overload is in another namespace.
struct Meta4 { Str d; };
namespace f {
int begin(ref<Str()>);
}
namespace g {
int begin(ref<Meta4()>);
}
int use4(ref<Str()> d) { return f::begin(d); }
