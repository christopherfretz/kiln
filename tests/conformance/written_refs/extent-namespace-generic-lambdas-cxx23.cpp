// A generic lambda at namespace scope with an explicit object parameter
// (spec/ast.md §18.14.11): its call operator is a template. `prior` read
// `noexcept(W<long>())` first, so the body's read raises no charge where
// it is written, but a constant evaluation that calls the operator walks
// its body (WP-4641): `k1` charges as `k2`, the same body without an
// earlier read of its part, does (WP-5089: no longer a known gap). A body
// that names a missed alias (`k3`, in a default template argument) puts
// its call operator template's pattern in `body_miss`, read by the
// specialization the evaluation calls, though no walk re-checks the name.
//@ std: c++23
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-namespace-generic-lambdas-cxx23.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
constexpr bool prior = noexcept(W<long>());
inline auto lame = [](this auto const &) -> bool { return noexcept(W<long>()); };
template <class T> using GE = IC<bool, decltype(lame){}() && sizeof(T)>;
using k1 = GE<int>;
inline auto lamf = [](this auto const &) -> bool { return noexcept(W<short>()); };
template <class T> using KE = IC<bool, decltype(lamf){}() && sizeof(T)>;
using k2 = KE<int>;
struct Meta {};
template <class T> struct Box { using type = T; };
template <bool B> struct PickM { using type = Meta; };
template <> struct PickM<false> { using type = int; };
using GT = Box<PickM<noexcept(W<long>())>::type>;
template <class L = decltype([](this auto const &) -> bool { return __is_same(GT::type, Meta); })>
struct D3 { using type = L; };
template <class T> using KD = IC<bool, D3<>::type{}() && sizeof(T)>;
using k3 = KD<int>;
static_assert(!k1::value && !k2::value && !k3::value);
