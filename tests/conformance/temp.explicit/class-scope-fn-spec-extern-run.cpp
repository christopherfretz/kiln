// [temp.explicit]/10, [temp.expl.spec]/2 (CWG 727, WP-4056):
// Under `extern template struct O<unsigned>;` + `template struct O<unsigned>;`
// across two translation units, class-scope explicit specializations of member
// function templates (`mt<int>()`, `mt<long>()`) and member variable templates
// (`Q<unsigned>::v<int>`, `Q<unsigned>::iv<int>`) link cleanly at default
// clang 22 compat (where the enclosing explicit instantiation leaves them out,
// matching clang 22) as well as `-fclang-compat=19`, while members of the
// class-scope class template explicit specialization (`I<int>::k()`, `vf()`)
// are provided by the explicit instantiation definition unit.
//@ expect: run
//@ unit: Inputs/class-scope-fn-spec-extern-def.cpp
//@ stdout: 2 3 5 10 2 5
#include "Inputs/class_scope_fn_spec_extern.h"

extern "C" int printf(const char *, ...);

extern template struct O<unsigned>;
extern template struct Q<unsigned>;

int main() {
  O<unsigned> o;
  O<unsigned>::I<int> i;
  printf("%d %d %d %d %d %d\n", o.mt<int>(), o.mt<long>(), i.k(), i.vf(),
         *&Q<unsigned>::v<int>, *&Q<unsigned>::iv<int>);
}
