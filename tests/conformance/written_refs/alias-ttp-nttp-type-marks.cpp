// WP-4600, [temp.arg.template]: both forms resolve dependent names in the
// parameter's own head, before the alias type-id runs its key scope.
//@ written-refs: alias-ttp-nttp-type-marks.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
template<class T> T make();
int *choose(...);
template<int *> struct Target {};

template<class T, template<decltype(choose(make<T>()))> class TT = Target>
using Alias = T;
template<class T> concept Defaulted = requires { typename Alias<T>; };
template<class T> concept Explicit = requires { typename Alias<T, Target>; };
static_assert(Defaulted<int> && Explicit<int>);
