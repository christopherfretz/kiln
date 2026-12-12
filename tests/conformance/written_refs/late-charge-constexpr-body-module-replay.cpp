// late-charge-constexpr-body-module-image.cpp's unit replayed by the
// importer (spec/ast.md §18.14.11, WP-5131): the importer parses the
// unit's bodies, so `lb::fb`'s body bit is pending on the key its own
// parse commits, and the same readers are charged; the same golden (the
// two files keep their code on the same lines).
//
//
//
//
//@ module: late_charge_body_mod=Inputs/late_charge_body_mod.cppm
//
//@ written-refs: late-charge-constexpr-body-module.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
import late_charge_body_mod;
template <class T, T V> struct IC { static constexpr T value = V; };
namespace lb { int f(Tag); }
long x1 = lb::p(lb::Tag{});
long x3 = lc::p(lc::Tag{});
template <class T> using A1 = IC<long, lb::fb() + 0 * sizeof(T)>;
template <class T> using C1 = IC<long, lb::fc() + 0 * sizeof(T)>;
template <class T> using A3 = IC<long, lc::fb() + 0 * sizeof(T)>;
template <class T> using C3 = IC<long, lc::fc() + 0 * sizeof(T)>;
using a1 = A1<char>;
using c1 = C1<char>;
using a3 = A3<char>;
using c3 = C3<char>;
static_assert(a1::value == 1 && c1::value == 2 && a3::value == 1 && c3::value == 2);
