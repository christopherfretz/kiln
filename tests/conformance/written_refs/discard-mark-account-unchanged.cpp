// Marks change no account (spec/ast.md §18.14.13): this unit's dump minus its
// `discarded-only=` lines equals its dump under -fkiln-discard-marks=off
// (checked by kiln_driver's written_refs_carry for every discard-mark-*
// test); its own golden pins the marks.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-account-unchanged.refs
#include "Inputs/discard_mark.h"
using namespace dm;
template <class F> class ref;
template <class R> class ref<R()> {
public:
  template <class C, class = enable_if_t<is_convertible<result_t<C>, R>::value>>
  ref(C &&) {}
};

template <class T> concept Viable = is_convertible<T, Str>::value;
void begin(const char *, ref<Str()>) {}
void begin(const char *, ref<Meta()>) {}
template <class T> requires Viable<T> int pick(T) { return 0; }
int pick(...) { return 1; }
void use() { begin("x", [] { return Str("detail"); }); }
int p1 = pick(Meta{});
int p2 = pick(Str("x"));
