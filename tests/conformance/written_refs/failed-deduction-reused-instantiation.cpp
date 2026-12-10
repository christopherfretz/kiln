// A repeated failed deduction that finds a class or variable template
// specialization, an initializer, or a constexpr function definition
// already instantiated records the delegations its first run received from
// that instantiation (spec/ast.md §18.9.3, §18.14.12, WP-4987).
//
// `cls`: the first `r = v` instantiates `and_<is_int<const char *&>>`
// while the signature of `opt::operator=` is substituted; its base-clause
// deduction of `and_fn(int)` fails and the caller, the `operator=`
// deduction, delegates to its key. The second `r = v` repeats the same
// deduction (the failed specialization is retired by the declaration in
// between); the class is complete, so it is reused, and the reuse gives the
// same delegation: the `operator=` key is not diverged.
// `var`: the same through a variable template's initializer (`and_v`).
// `fn`: the same through a constexpr function template whose body
// instantiates the class; the deduction fails on its own lookup
// (`enable_if<false>::type`), not on a child, after that delegation.
// `other`: a different deduction that only reuses `cls`'s specialization
// receives the same delegation.
// `neg`: a repeat whose own substitution changes (a newly declared
// `first_fn` moves the failure point) is still diverged, though it reuses
// the specialization its first run instantiated.
//@ std: c++17
//@ args: -fclang-compat=19 -fkiln-written-ref-keys
//@ written-refs: failed-deduction-reused-instantiation.refs

template<bool B, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<bool v> struct bool_c { static constexpr bool value = v; };
template<class B> auto and_fn(int) -> typename enable_if<B::value, bool_c<true>>::type;
template<class B> auto and_fn(...) -> bool_c<false>;
template<class B> struct and_ : decltype(and_fn<B>(0)) {};
template<class B> constexpr bool and_v = and_<B>::value;
template<class T> struct is_int : bool_c<false> {};

namespace cls {
struct opt {
  opt(const char *);
  template<class U> typename enable_if<and_<is_int<U>>::value, opt &>::type operator=(U &&);
};
void a(opt &r, const char *v) { r = v; }
void b(opt &r, const char *v) { r = v; }
} // namespace cls

namespace var {
struct opt {
  opt(int *);
  template<class U> typename enable_if<and_v<is_int<U *>>, opt &>::type operator=(U *);
};
void a(opt &r, int *v) { r = v; }
void b(opt &r, int *v) { r = v; }
} // namespace var

namespace fn {
struct check {
  template<class U> static constexpr bool ok() { return and_<is_int<U>>::value; }
};
struct node;
struct pr {
  template<class U, typename enable_if<check::ok<U>(), bool>::type = true> pr(U &&);
  pr(node *);
};
void a(node *n) { pr p(n); }
void b(node *n) { pr p(n); }
} // namespace fn

namespace other {
struct box {
  box(const char *);
  template<class U> typename enable_if<and_<is_int<U>>::value, box &>::type operator=(U &&);
};
void c(box &r, const char *v) { r = v; }
} // namespace other

namespace neg {
struct Tag {};
template<class T> auto probe(T t) -> decltype(and_<is_int<T>>::value, first_fn(t), second_fn(t), 0);
long probe(...);
long before = probe(Tag{});
int first_fn(Tag);
long after = probe(Tag{});
} // namespace neg
