// [temp.expl.spec]/2 (CWG727), [temp.expl.spec]/7, [module.reach]/2
// (WP-3861): an importer instantiates a module's class template whose
// class-scope specialization `Q(T)` of `template <class U> explicit Q(U *)`
// only an instantiation matches: `Q<int *>::Q(int *)` is that
// specialization, explicit like the template, and its definition is the
// one written in the class.
//@ expect: run
//@ std: c++20
//@ module: icspec=Inputs/in-class-ctor-spec.cppm
import icspec;
char f(...);
int f(Q<int *>);
static_assert(sizeof(f((int *)0)) == 1);
static_assert(!__is_convertible(int *, Q<int *>));
static_assert(__is_constructible(Q<int *>, int *));
int main() { return Q<int *>((int *)0).v == 2 ? 0 : 1; }
