// [temp.deduct.call]/1: the trailing pack of a non-deduced context
// (p1-non-deduced-pack-conversion.cpp) still has one element per remaining
// argument, so a pack deduced with another length from an earlier parameter
// fails deduction. The function type is then never formed: `Hard` would be
// an error outside the immediate context. (g++ checks the length after it
// forms the type when there are more arguments than elements.)
//@ std: c++17
//@ expect: compile-fail
//@ strict-diags
//@ diag: 38:3 error "no matching function for call to 'f'"
//@ diag: 32:55 note "candidate template ignored: deduced packs of different lengths for parameter 'P' (<int> vs. <(no value), (no value)>)"
//@ diag: 39:3 error "no matching function for call to 'f'"
//@ diag: 32:55 note "candidate template ignored: deduced packs of different lengths for parameter 'P' (<int, char> vs. <(no value)>)"
//@ diag: 40:3 error "no matching function for call to 'f'"
//@ diag: 32:55 note "candidate template ignored: deduced packs of different lengths for parameter 'P' (<int> vs. <>)"
//@ diag: 41:3 error "no matching function for call to 'g'"
//@ diag: 33:54 note "candidate template ignored: substitution failure: deduced incomplete pack <(no value)> for template parameter 'P'"
//@ diag: 42:3 error "no matching function for call to 'g'"
//@ diag: 33:54 note "candidate template ignored: substitution failure: deduced incomplete pack <int, (no value)> for template parameter 'P'"
//@ diag: 43:3 error "no matching function for call to 'h'"
//@ diag: 35:55 note "candidate function template not viable: no known conversion from 'int' to 'Drop<P>' (aka 'int *') for 2nd argument"
//@ diag: 44:3 error "no matching function for call to 'h'"
//@ diag: 35:55 note "candidate function template not viable: no known conversion from 'int' to 'Drop<P>' (aka 'int *') for 3rd argument"
//@ diag: 45:3 error "no matching function for call to 'g'"
//@ diag: 33:54 note "candidate function [with P = <int, char>] not viable: requires 2 arguments, but 1 was provided"
//@ diag: 46:3 error "no matching function for call to 'two'"
//@ diag: 36:39 note "candidate template ignored: substitution failure [with P = <int>, Q = <char, char>]: pack expansion contains parameter packs 'P' and 'Q' that have different lengths (1 vs. 2)"
template <class...> struct List {};
template <class T> struct Box { using type = int; };
template <class T, class U> struct Two { using type = int; };
template <class T> struct Hard { static_assert(sizeof(T) == 0); using type = int; };
template <class... P> typename Hard<List<P...>>::type f(List<P...>, typename Box<P>::type *...);
template <class... P> typename Box<List<P...>>::type g(typename Box<P>::type *...);
template <class> using Drop = int *;
template <class... P> typename Hard<List<P...>>::type h(List<P...>, Drop<P>...);
template <class... P, class... Q> int two(List<Q...>, typename Two<P, Q>::type *...);
void t() {
  f(List<int>(), nullptr, nullptr);
  f(List<int, char>(), nullptr);
  f(List<int>());
  g(nullptr);
  g<int>(nullptr, nullptr);
  h(List<int>(), 1);
  h(List<int, char>(), nullptr, 1);
  g<int, char>(nullptr);
  two<int>(List<char, char>(), nullptr, nullptr);
}
