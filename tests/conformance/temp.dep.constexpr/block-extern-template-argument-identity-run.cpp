// Block-scope externs bind the same namespace object across specializations.
// A function template's local static has its own identity in each specialization.
//@ std: c++20
//@ expect: run
//@ xfail(gcc): keys an argument through the block extern separately from the namespace declaration

template<int *> struct IncompletePointer;
template<int &> struct IncompleteReference;
template<void (*)()> struct IncompleteFunctionPointer;

template<class T> void uninstantiated() {
  extern int first_declaration;
  IncompletePointer<&first_declaration> pointer;
  IncompleteReference<first_declaration> reference;
  extern void first_function_declaration();
  IncompleteFunctionPointer<&first_function_declaration> function_pointer;
}
int first_declaration;
void first_function_declaration();

template<int *Argument> struct Pointer {
  static int *address() { return Argument; }
};

int shared_before;
template<class T> auto with_prior_declaration() {
  extern int shared_before;
  return Pointer<&shared_before>{};
}

namespace Named {
template<class T> auto with_later_declaration() {
  extern int shared_after;
  return Pointer<&shared_after>{};
}
}
auto named_int = Named::with_later_declaration<int>();
auto named_long = Named::with_later_declaration<long>();
namespace Named { int shared_after; }
int shared_after;

template<class T> auto with_local_static() {
  static int local;
  return Pointer<&local>{};
}

using BeforeInt = decltype(with_prior_declaration<int>());
using BeforeLong = decltype(with_prior_declaration<long>());
using LocalInt = decltype(with_local_static<int>());
using LocalLong = decltype(with_local_static<long>());
static_assert(__is_same(BeforeInt, BeforeLong));
static_assert(__is_same(BeforeInt, Pointer<&shared_before>));
static_assert(__is_same(decltype(named_int), decltype(named_long)));
static_assert(__is_same(decltype(named_int), Pointer<&Named::shared_after>));
static_assert(!__is_same(LocalInt, LocalLong));

int main() {
  if (BeforeInt::address() != &shared_before || BeforeInt::address() != BeforeLong::address()) return 1;
  if (named_int.address() != &Named::shared_after || named_long.address() != named_int.address()) return 2;
  if (named_long.address() == &shared_after) return 3;
  if (LocalInt::address() == LocalLong::address()) return 4;
}
