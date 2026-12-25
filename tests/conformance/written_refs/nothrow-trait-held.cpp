// A nothrow trait whose evaluation in a template definition ran into an
// ill-formed exception specification is evaluated again by each
// instantiation (spec/sema-templates.md §9): the undone attempt is counted,
// so no key of a reader of the trait is certified complete, and the class
// is completed later, so the instantiations are well-formed (WP-5832).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: nothrow-trait-held.refs
struct Later;
template <class U> struct Ptr { U *p; Ptr() noexcept(sizeof(U) == 4) {} };
struct Z { Ptr<Later> x; };
struct Meta { using type = int; }; struct Other { using type = long; };
template <bool B, class A, class C> struct Pick { using type = A; };
template <class A, class C> struct Pick<false, A, C> { using type = C; };
template <class T> struct H : Pick<__is_nothrow_constructible(Z), Meta, Other>::type { typename H::type m; };
template <class T> using Al = typename Pick<__is_nothrow_constructible(Z) && sizeof(T), Meta, Other>::type::type;
template <class T> concept Co = __is_nothrow_constructible(Z) && requires { typename Pick<__is_nothrow_constructible(Z), T, Other>::type::type; };
template <class T> constexpr int w = __is_nothrow_constructible(Z) ? sizeof(typename T::type) : 2;
struct Later { int i; };
H<int> h; Al<int> a; bool c = Co<Meta>; int d = w<Meta>;
