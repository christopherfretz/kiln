// Seventeen calls root one key (spec/ast.md §18.14.13): sixteen roots are
// named and `more=1` counts the rest.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-roots-many.refs
#include "Inputs/discard_mark.h"
using namespace dm;
template <class F> class ref;
template <class R> class ref<R()> {
public:
  template <class C, class = enable_if_t<is_convertible<result_t<C>, R>::value>>
  ref(C &&) {}
};

struct MakeStr { Str operator()() const; };
void begin(const char *, ref<Str()>) {}
void begin(const char *, ref<Meta()>) {}
void use0() { begin("x", MakeStr{}); }
void use1() { begin("x", MakeStr{}); }
void use2() { begin("x", MakeStr{}); }
void use3() { begin("x", MakeStr{}); }
void use4() { begin("x", MakeStr{}); }
void use5() { begin("x", MakeStr{}); }
void use6() { begin("x", MakeStr{}); }
void use7() { begin("x", MakeStr{}); }
void use8() { begin("x", MakeStr{}); }
void use9() { begin("x", MakeStr{}); }
void use10() { begin("x", MakeStr{}); }
void use11() { begin("x", MakeStr{}); }
void use12() { begin("x", MakeStr{}); }
void use13() { begin("x", MakeStr{}); }
void use14() { begin("x", MakeStr{}); }
void use15() { begin("x", MakeStr{}); }
void use16() { begin("x", MakeStr{}); }
