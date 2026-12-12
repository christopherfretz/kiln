// A late charge of a `BaseClause` key reaches a consumer that reads the
// class's base choice through a memoized entity (WP-5151, spec/ast.md
// §18.14.11). `and_<ns::Tag>`'s base clause makes a failed deduction of
// `and_fn(int)` (no `first_fn` yet), so it selects `IC<bool, false>`. The
// signature of `h<ns::Tag>` reads `and_<ns::Tag>::value` through that base
// while the key is still certified: its extent's bit waits on the key. The
// call after `first_fn` is declared passes the step, marks the `Deduction`
// key `diverged` and so charges the `BaseClause` key, which delegates to
// it. `U<ns::Tag>` finds `h<ns::Tag>` in the function specialization memo
// and reads its bit: charged at the end of the unit, whether the alias is
// formed after the late charge (`ns`) or before it (`o`). When `first_fn`
// is declared before the signature is formed (`e`), or nothing is declared
// between the two deductions (`c`), the base clause certifies and so does
// the same consumer.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: late-charge-memoized-signature.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class B> auto and_fn(int) -> decltype(first_fn(B{}), IC<bool, true>{});
template <class B> IC<bool, false> and_fn(...);
template <class B> struct and_ : decltype(and_fn<B>(0)) {};
template <bool> struct Sel {};
template <class T> auto h(T) -> Sel<and_<T>::value>;
template <class T> using U = decltype(h(T{}));

namespace ns { struct Tag {}; }
using H_ns = decltype(h(ns::Tag{}));
namespace ns { int first_fn(Tag); }
auto r_ns = and_fn<ns::Tag>(0);
U<ns::Tag> *u_ns;

namespace o { struct Tag {}; }
using H_o = decltype(h(o::Tag{}));
U<o::Tag> *u_o;
namespace o { int first_fn(Tag); }
auto r_o = and_fn<o::Tag>(0);

namespace e { struct Tag {}; }
namespace e { int first_fn(Tag); }
using H_e = decltype(h(e::Tag{}));
auto r_e = and_fn<e::Tag>(0);
U<e::Tag> *u_e;

namespace c { struct Tag {}; }
using H_c = decltype(h(c::Tag{}));
auto r_c = and_fn<c::Tag>(0);
U<c::Tag> *u_c;

// The same base choice read by other holders whose bit a later consumer
// reads: a non-template function's declaration (`f`), a trait in a
// function template's signature (`t`), a derived-to-base conversion in one
// (`v`), a constexpr variable (`x`), and a signature that finds `h` in the
// memo in turn (`k`); each charged.
namespace f { struct Tag {}; }
using A_f = decltype(sizeof(and_<f::Tag>));
auto fn_f(f::Tag) -> Sel<and_<f::Tag>::value>;
namespace f { int first_fn(Tag); }
auto r_f = and_fn<f::Tag>(0);
template <class T> using U_f = decltype(fn_f(T{}));
U_f<f::Tag> *u_f;

template <class T> auto h_t(T) -> Sel<__is_base_of(IC<bool, true>, and_<T>)>;
namespace t { struct Tag {}; }
using H_t = decltype(h_t(t::Tag{}));
namespace t { int first_fn(Tag); }
auto r_t = and_fn<t::Tag>(0);
template <class T> using U_t = decltype(h_t(T{}));
U_t<t::Tag> *u_t;

char conv(IC<bool, true>);
long conv(IC<bool, false>);
template <class T> auto h_v(T) -> Sel<sizeof(conv(and_<T>{})) == 1>;
namespace v { struct Tag {}; }
using H_v = decltype(h_v(v::Tag{}));
namespace v { int first_fn(Tag); }
auto r_v = and_fn<v::Tag>(0);
template <class T> using U_v = decltype(h_v(T{}));
U_v<v::Tag> *u_v;

namespace x { struct Tag {}; }
using A_x = decltype(sizeof(and_<x::Tag>));
constexpr bool b_x = and_<x::Tag>::value;
namespace x { int first_fn(Tag); }
auto r_x = and_fn<x::Tag>(0);
template <class T> using U_x = Sel<(b_x && sizeof(T))>;
U_x<x::Tag> *u_x;

template <class T> auto h_k(T t) -> decltype(h(t));
namespace k { struct Tag {}; }
using H_k = decltype(h(k::Tag{}));
namespace k { int first_fn(Tag); }
auto r_k = and_fn<k::Tag>(0);
template <class T> using U_k = decltype(h_k(T{}));
U_k<k::Tag> *u_k;
