// [temp.deduct.call]/1: the trailing pack of a non-deduced context
// (p1-non-deduced-pack-conversion.cpp) still has one element per remaining
// argument, so a pack deduced with another length from an earlier parameter
// fails deduction. The function type is then never formed: `Hard` would be
// an error outside the immediate context. (g++ checks the length after it
// forms the type when there are more arguments than elements.)
//@ std: c++17
//@ expect: compile-fail
//@ strict-diags
//@ diag: 32:3 error "no matching function for call to 'f'"
//@ diag: 27:55 note "candidate template ignored: deduced packs of different lengths for parameter 'P' (<int> vs. <(no value), (no value)>)"
//@ diag: 33:3 error "no matching function for call to 'f'"
//@ diag: 27:55 note "candidate template ignored: deduced packs of different lengths for parameter 'P' (<int, char> vs. <(no value)>)"
//@ diag: 34:3 error "no matching function for call to 'f'"
//@ diag: 27:55 note "candidate template ignored: deduced packs of different lengths for parameter 'P' (<int> vs. <>)"
//@ diag: 35:3 error "no matching function for call to 'g'"
//@ diag: 28:54 note "candidate template ignored: substitution failure: deduced incomplete pack <(no value)> for template parameter 'P'"
//@ diag: 36:3 error "no matching function for call to 'g'"
//@ diag: 28:54 note "candidate template ignored: substitution failure: deduced incomplete pack <int, (no value)> for template parameter 'P'"
//@ diag: 37:3 error "no matching function for call to 'h'"
//@ diag: 30:55 note "candidate function template not viable: no known conversion from 'int' to 'Drop<P>' (aka 'int *') for 2nd argument"
//@ diag: 38:3 error "no matching function for call to 'h'"
//@ diag: 30:55 note "candidate function template not viable: no known conversion from 'int' to 'Drop<P>' (aka 'int *') for 3rd argument"
template <class...> struct List {};
template <class T> struct Box { using type = int; };
template <class T> struct Hard { static_assert(sizeof(T) == 0); using type = int; };
template <class... P> typename Hard<List<P...>>::type f(List<P...>, typename Box<P>::type *...);
template <class... P> typename Box<List<P...>>::type g(typename Box<P>::type *...);
template <class> using Drop = int *;
template <class... P> typename Hard<List<P...>>::type h(List<P...>, Drop<P>...);
void t() {
  f(List<int>(), nullptr, nullptr);
  f(List<int, char>(), nullptr);
  f(List<int>());
  g(nullptr);
  g<int>(nullptr, nullptr);
  h(List<int>(), 1);
  h(List<int, char>(), nullptr, 1);
}
