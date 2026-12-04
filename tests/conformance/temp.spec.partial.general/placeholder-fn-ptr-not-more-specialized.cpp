// [temp.spec.partial.general]/9.2, [temp.deduct.type]/20 (WP-4224): a partial
// specialization with bare `auto P` is not more specialized than a primary
// template with `auto (*P)(int)` (`auto` matches the synthesized `auto (*)(int)`
// type, so the primary is at least as specialized as the partial).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 11:26 error "class template partial specialization is not more specialized than the primary template"
//@ diag: 10:34 note "template is declared here"
template <auto (*P)(int)> struct W { static constexpr int v = 1; };
template <auto P> struct W<P> { static constexpr int v = 2; };

// Valid: `auto (*P)(int)` is more specialized than `auto *P`, and
// `int (*P)(int)` is more specialized than `auto (*P)(int)`.
template <auto *P> struct Ok1 {};
template <auto (*P)(int)> struct Ok1<P> {};
template <auto (*P)(int)> struct Ok2 {};
template <int (*P)(int)> struct Ok2<P> {};
