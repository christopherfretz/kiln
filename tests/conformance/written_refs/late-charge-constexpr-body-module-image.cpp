// A constexpr body's pending body bit in a module unit (WP-5131, spec/ast.md
// §18.14.11): `lb::fb` makes a failed deduction in the unit, so its body
// bit is pending on the key, and the declaration image carries both. The
// importer declares what ADL now finds and repeats the call, which marks
// the carried key diverged; the importer's keys that evaluate the body,
// directly (`A1`) or through a nested call (`C1`), are charged at its end
// of unit. `lc` is the clean twin: nothing is declared, the repeat fails
// the same way, and its readers stay certified (`A3`, `C3`).
// late-charge-constexpr-body-module-replay.cpp has the same golden.
//@ module: late_charge_body_mod=Inputs/late_charge_body_mod.cppm
//@ two-step
//@ written-refs: late-charge-constexpr-body-module.refs
//@ args: -fkiln-written-ref-keys -fkiln-bmi-image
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
